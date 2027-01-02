//! AMD's IOMMU. Register and table layouts are from "AMD I/O Virtualization Technology (IOMMU)
//! Specification", 48882, chapters 2, 3 and 5.
//!
//! It differs from Intel's in three ways that matter here. One table has an entry for each device that
//! there could be, and a device whose entry is empty may do anything. So the whole table is filled with
//! refusals first. Orders go through a queue in memory. And whatever a device tried in vain is written to
//! memory as well, for us to read.
use super::*;
use crate::pci;

pub(super) struct Unit {
    base: u64,
    table: DeviceTable,
    /// Orders for the unit, and the place after the last.
    orders: Shared,
    next: u64,
    /// The unit writes a number here when it has done all orders before.
    done: Shared,
    count: u64,
    /// What devices tried in vain, and the place of the next that we haven't read.
    events: Shared,
    read: u64,
    /// Devices with a driver that are in there, and that nobody was told about yet.
    strayed: Vec<Device>,
}

// Kinds of parts of the firmware's table, called IVRS. A unit can be in it up to three times, for older and newer
// systems. All of these have the same start, and then a list of devices.
const UNITS: [u8; 3] = [0x10, 0x11, 0x40];
const MEMORY: [u8; 3] = [0x20, 0x21, 0x22];
/// A unit's registers, as far as we use them.
pub(super) const REGISTERS: u64 = 0x4000;
/// Of page tables. That is enough for 256 TB, and every unit can do it.
pub(super) const LEVELS: u32 = 4;

/// An entry in a unit's list of devices: its place and its length. None at the end, or if it is broken
/// or of a kind that isn't known, whose length nobody can tell.
fn entry(at: u64, end: u64) -> Option<(u64, u64)> {
    if at + 4 > end {
        return None;
    }
    let length = match get8(at) {
        kind @ 0..0x80 => 4 << (kind >> 6),
        0xF0 if at + 22 <= end => 22 + get8(at + 21) as u64,
        _ => return None,
    };
    (at + length <= end).then_some((at, length))
}
fn entries(unit: Part) -> impl Iterator<Item = u64> {
    let start = unit.at + if get8(unit.at) == UNITS[0] { 24 } else { 40 };
    core::iter::successors(entry(start, unit.end), move |e| entry(e.0 + e.1, unit.end)).map(|e| e.0)
}
/// Whether all in this part lies inside it. The list of devices is looked at when it is read.
pub(super) fn holds(part: Part) -> bool {
    let least = match get8(part.at) {
        kind if kind == UNITS[0] => 24,
        kind if UNITS.contains(&kind) => 40,
        kind if MEMORY.contains(&kind) => 32,
        _ => 4,
    };
    part.end - part.at >= least
}
/// The firmware gives the first byte and how many there are.
pub(super) fn memory(part: Part) -> Option<(u64, u64)> {
    if !MEMORY.contains(&get8(part.at)) || rights(part) == 0 {
        return None;
    }
    let (first, size) = (get64(part.at + 16), get64(part.at + 24));
    pages(first, first.checked_add(size.checked_sub(1)?)?)
}
/// What devices may do with a part that is memory.
fn rights(part: Part) -> u64 {
    match get8(part.at + 1) {
        // Out of the unit's reach altogether, in the firmware's words. We let only the devices that it names have it.
        flags if flags & 8 != 0 => READ | WRITE,
        flags if flags & 1 != 0 => (flags >> 1 & 3) as u64,
        _ => 0,
    }
}
pub(super) fn find(parts: impl Iterator<Item = Part> + Clone, apart: impl Fn(u64, u64) -> bool) -> Option<Found> {
    let mut found = Found::new(Maker::Amd);
    // Devices that appear to the unit as another, such as those behind an old bridge: first, last, and as which.
    let mut aliases: Vec<(u16, u16, u16)> = Vec::new();
    for p in parts.clone().filter(|p| UNITS.contains(&get8(p.at))) {
        let base = get64(p.at + 8);
        if base == 0 || base % REGISTERS != 0 {
            return None;
        }
        // A PCI segment. We know of devices in the first only.
        if get16(p.at + 16) != 0 {
            found.whole = false;
            continue;
        }
        let i = found.places.iter().position(|q| q.base == base).unwrap_or_else(|| {
            found.places.push(Place { base, all: false, listed: Vec::new(), flags: get8(p.at + 1) });
            found.places.len() - 1
        });
        let place = &mut found.places[i];
        let (mut first, mut alias) = (0, None);
        for e in entries(p) {
            let device = get16(e + 1);
            let mut add = |first, last| {
                if !place.listed.contains(&(first, last)) {
                    place.listed.push((first, last));
                }
            };
            match get8(e) {
                1 => place.all = true,
                2 | 0x46 | 0xF0 => add(device, device),
                0x42 => {
                    add(device, device);
                    add(get16(e + 5), get16(e + 5));
                    aliases.push((device, device, get16(e + 5)));
                }
                // The start of a range, whose end comes next.
                3 | 0x47 => (first, alias) = (device, None),
                0x43 => (first, alias) = (device, Some(get16(e + 5))),
                4 => {
                    add(first, device);
                    if let Some(alias) = alias.take() {
                        add(alias, alias);
                        aliases.push((first, device, alias));
                    }
                }
                _ => {}
            }
        }
    }
    // Real firmware leaves out the bridge to the processor, and the units themselves. Neither does
    // anything for anybody else.
    found.whole &= pci::devices().all(|d| matches!(d.config(8) >> 16, 0x0600 | 0x0806) || in_charge(found.places.iter(), d).is_some());
    for p in parts.filter(|p| get16(p.at + 2) >= 32 && get16(p.at + 8) == 0) {
        let Some((start, end)) = memory(p).filter(|m| apart(m.0, m.1)) else { continue };
        let named = match get8(p.at) {
            0x20 => (0, u16::MAX),
            0x21 => (get16(p.at + 4), get16(p.at + 4)),
            _ => (get16(p.at + 4), get16(p.at + 6)),
        };
        let others = aliases.iter().filter(|a| a.0 <= named.1 && named.0 <= a.1).map(|a| (a.2, a.2));
        found.kept.push(Kept { start, end, rights: rights(p), devices: core::iter::once(named).chain(others).collect() });
    }
    Some(found)
}

// Entries of page tables. Each says how many levels are below it, and what is allowed there.
pub(super) fn onward(table: u64, level: u32) -> u64 {
    table | 1 | (level as u64) << 9 | (READ | WRITE) << 61
}
pub(super) fn leaf(page: u64, rights: u64) -> u64 {
    // Bit 60: always by way of the processor's cache, whatever the device says.
    page | 1 | 1 << 60 | rights << 61
}

/// A page that the unit reads and may write at any time, so nobody gets a reference to what is in it.
struct Shared(Frame);
impl Shared {
    fn new() -> Option<Self> {
        Some(Shared(clean(Frame::new()?)))
    }
    fn at(&self, offset: u64) -> *mut u64 {
        (self.0.address() + offset % PAGE as u64 / 8 * 8) as *mut u64
    }
    fn get(&self, offset: u64) -> u64 {
        // SAFETY: `at` stays inside a page that we own.
        unsafe { self.at(offset).read_volatile() }
    }
    fn put(&self, offset: u64, value: u64) {
        // SAFETY: as above.
        unsafe { self.at(offset).write_volatile(value) };
    }
}

/// The table with an entry for each device that there could be. All units use the same, and it is
/// never freed.
#[derive(Clone, Copy)]
struct DeviceTable { at: u64, nothing: u64 }
/// How many entries of 32 bytes it has.
const DEVICES: u64 = 1 << 16;
impl DeviceTable {
    /// One in which every device is refused everything.
    fn new() -> Option<Self> {
        let nothing = clean(Frame::new()?);
        let table = DeviceTable { at: crate::memory::in_one_piece(DEVICES * 32)?, nothing: nothing.address() };
        core::mem::forget(nothing);
        for device in 0..=u16::MAX {
            table.refuse(device);
        }
        Some(table)
    }
    /// An entry has four numbers, and the last stays 0.
    fn write(&self, device: u16, number: u64, value: u64) {
        let at = self.at + device as u64 * 32 + number * 8;
        // SAFETY: the table has an entry for every device, and is ours. The unit only reads it.
        unsafe { (at as *mut u64).write_volatile(value) };
        push_out(at, 8);
    }
    // In both of these, the first number decides, and it changes at a moment when the others fit it.
    //
    // The third is the same in both but for bit 5: there is a list of interrupts (bit 0), and it is empty.

    /// No memory and no interrupts. The table for its memory is an empty one, and it may neither read nor write
    /// there. One of these would do, but QEMU 10.2 takes an entry without a table for permission.
    fn refuse(&self, device: u16) {
        self.write(device, 0, self.nothing | (LEVELS as u64) << 9 | 3);
        // What it tries isn't written down, so that it can't keep others from being caught.
        self.write(device, 2, 1 | 1 << 5);
        self.write(device, 1, 1 << 34);
    }
    /// All memory, and no interrupts: it may read and write, and no levels of tables say where.
    fn spare(&self, device: u16, domain: u64) {
        self.write(device, 1, domain | 1 << 34);
        self.write(device, 2, 1 | 1 << 5);
        self.write(device, 0, 3 | (READ | WRITE) << 61);
    }
    /// What its tables say, and no interrupts. `quiet`: what else it tries isn't written down.
    fn allow(&self, device: u16, domain: u64, tables: &Tables, quiet: bool) {
        self.write(device, 1, domain | (quiet as u64) << 34);
        self.write(device, 2, 1 | (quiet as u64) << 5);
        self.write(device, 0, tables.root.address() | (LEVELS as u64) << 9 | 3 | (READ | WRITE) << 61);
    }
}

/// Switch on each unit that can block devices, but not for the `spared` ones.
/// # Safety
/// As for `init`.
pub(super) unsafe fn start(places: &[Place], kept: &[Kept], spared: &[Device]) -> Vec<Option<super::Unit>> {
    // Everything is in the table before a unit looks at it, so that no device is without its
    // memory for a moment longer than it takes to switch over.
    let Some((table, mut numbers)) = DeviceTable::new().and_then(|t| Some((t, allow_kept(&t, kept)?))) else {
        return places.iter().map(|_| None).collect();
    };
    for device in spared {
        numbers += 1;
        table.spare(device.0, DEVICES - numbers);
    }
    let devices: Vec<(u16, u16)> = kept.iter().flat_map(|k| k.devices.iter().copied()).chain(spared.iter().map(|d| (d.0, d.0))).collect();
    places.iter().map(|place| {
        // SAFETY: by our contract.
        let unit = unsafe { Unit::start(place, table) }?;
        // 0 is that of the devices that are refused everything.
        Some(super::Unit::new(Hardware::Amd(unit), 1..DEVICES - numbers, devices.clone()))
    }).collect()
}
/// Give devices the memory that they still need. Returns how many numbers of domains that took, from the highest down.
fn allow_kept(table: &DeviceTable, kept: &[Kept]) -> Option<u64> {
    // The firmware may name all devices at once, so those that need the same share their tables.
    let mut starts: Vec<u32> = kept.iter().flat_map(|k| k.devices.iter().flat_map(|d| [d.0 as u32, d.1 as u32 + 1])).collect();
    starts.sort_unstable();
    starts.dedup();
    let mut made: Vec<(Vec<usize>, Tables)> = Vec::new();
    for (start, end) in starts.iter().zip(starts.iter().skip(1)) {
        let needs: Vec<usize> = (0..kept.len()).filter(|i| among(&kept[*i].devices, Device(*start as u16))).collect();
        if needs.is_empty() {
            continue;
        }
        let i = match made.iter().position(|m| m.0 == needs) {
            Some(i) => i,
            None => {
                let tables = Tables::for_kept(Maker::Amd, LEVELS, needs.iter().map(|i| &kept[*i]))?;
                made.push((needs, tables));
                made.len() - 1
            }
        };
        for device in *start..*end {
            table.allow(device as u16, DEVICES - 1 - i as u64, &made[i].1, true);
        }
    }
    let numbers = made.len() as u64;
    // For as long as Cairn runs.
    core::mem::forget(made);
    Some(numbers)
}

// Registers.
const DEVICE_TABLE: u64 = 0;
const ORDERS: u64 = 8;
const EVENTS: u64 = 0x10;
const CONTROL: u64 = 0x18;
const LEFT_OUT: u64 = 0x20;
const FEATURES: u64 = 0x30;
const ORDERS_DONE: u64 = 0x2000;
const ORDERS_END: u64 = 0x2008;
const EVENTS_READ: u64 = 0x2010;
const EVENTS_END: u64 = 0x2018;
const STATE: u64 = 0x2020;
/// The size of a queue of one page, as the unit wants it: 256 places of 16 bytes.
const ONE_PAGE: u64 = 8 << 56;
/// Everything in CONTROL that we decide ourselves. The rest stays as the firmware had it, such as what
/// it set for the chip's own needs.
///
/// These are: on, tunnel, event log and its interrupts (0 to 4), how to treat other traffic (8 to 11), orders, requests by
/// devices for pages, and what virtual machines use (12 to 17, 25, 28, 29), second logs (30 to 33), a table in several
/// pieces (34 to 36), and interrupts in the newer format (50, 51).
const OURS: u64 = 0x1F | 0xF << 8 | 0x3F << 12 | 1 << 25 | 0x1FF << 28 | 3 << 50;

// Orders.
fn wait_for(place: u64, number: u64) -> [u64; 2] { [1 << 60 | place | 1, number] }
fn forget_entry(device: u16) -> [u64; 2] { [2 << 60 | device as u64, 0] }
/// All pages, and the tables that lead to them.
fn forget_pages(domain: u64) -> [u64; 2] { [3 << 60 | domain << 32, 0x7FFF_FFFF_FFFF_F000 | 3] }
fn forget_interrupts(device: u16) -> [u64; 2] { [5 << 60 | device as u64, 0] }
const FORGET_ALL: [u64; 2] = [8 << 60, 0];

impl Unit {
    /// None if it can't block devices.
    /// # Safety
    /// As for `init`, for one unit.
    unsafe fn start(place: &Place, table: DeviceTable) -> Option<Unit> {
        let base = place.base;
        let (control, can) = (read64(base, CONTROL), read64(base, FEATURES));
        // All ones: nothing is there. The other is a unit that can't limit memory.
        if control == u64::MAX || can >> 10 & 3 == 3 {
            return None;
        }
        let mut unit = Unit { base, table, orders: Shared::new()?, next: 0, done: Shared::new()?, count: 0, events: Shared::new()?, read: 0, strayed: Vec::new() };
        // The firmware may have used it. It has to stop before it is told of other places.
        let rest = control & !OURS;
        write64(base, CONTROL, control & !(OURS & !1));
        write64(base, CONTROL, rest);
        wait(|| read64(base, STATE) & (1 << 3 | 1 << 4 | 1 << 7 | 1 << 8) == 0);
        write64(base, DEVICE_TABLE, table.at | (DEVICES * 32 / PAGE as u64 - 1));
        write64(base, ORDERS, unit.orders.0.address() | ONE_PAGE);
        write64(base, ORDERS_DONE, 0);
        write64(base, ORDERS_END, 0);
        // Firmware may also have opened a part of memory to all devices.
        write64(base, LEFT_OUT, 0);
        write64(base, LEFT_OUT + 8, 0);
        // What the firmware wishes, and bit 10: look for our tables in the processor's cache too.
        let wishes = [(0, 1), (1, 8), (2, 9), (3, 11)].iter().map(|(from, to)| (place.flags as u64 >> from & 1) << to).sum::<u64>();
        let control = rest | wishes | 1 << 10 | 1 << 12 | 1;
        write64(base, CONTROL, control);
        unit.start_events();
        // Units that don't know how to forget everything at once are told one by one.
        let each = || 0..=u16::MAX;
        let all = can >> 6 & 1 == 1;
        let started = (all && unit.order([FORGET_ALL].into_iter()) || !all && unit.order(each().map(|d| forget_pages(d as u64)).chain(each().map(forget_interrupts))))
            // QEMU 10.2 only starts to hold a device back when it is told about its entry.
            && unit.order(each().map(forget_entry));
        if !started {
            // It may still use these pages, so never give them out again.
            core::mem::forget(unit);
            return None;
        }
        Some(unit)
    }
    /// Have the unit do something. False if it doesn't say that it has.
    fn order(&mut self, orders: impl Iterator<Item = [u64; 2]>) -> bool {
        let mut orders = orders.peekable();
        while orders.peek().is_some() {
            self.count += 1;
            // Far fewer than there are places, so the last part was done long before we come round again.
            for order in orders.by_ref().take(200).chain([wait_for(self.done.0.address(), self.count)]) {
                self.orders.put(self.next, order[0]);
                self.orders.put(self.next + 8, order[1]);
                push_out(self.orders.at(self.next) as u64, 16);
                self.next = (self.next + 16) % PAGE as u64;
            }
            write64(self.base, ORDERS_END, self.next);
            if !wait(|| self.done.get(0) == self.count) {
                return false;
            }
        }
        true
    }
    pub fn connect(&mut self, device: Device, domain: u64, tables: &Tables) {
        self.table.allow(device.0, domain, tables, false);
    }
    pub fn disconnect(&mut self, device: Device) {
        self.table.refuse(device.0);
    }
    /// Once the unit has done this, no transfer that it let through before is still under way.
    pub fn forget(&mut self, device: Device, domain: u64) -> bool {
        self.order([forget_entry(device.0), forget_pages(domain)].into_iter())
    }

    /// Start to write down what devices try in vain, in an empty list.
    fn start_events(&mut self) {
        for at in (0..PAGE as u64).step_by(8) {
            self.events.put(at, 0);
        }
        // What it says about earlier ones goes when ones are written there.
        write64(self.base, STATE, 0x667);
        write64(self.base, EVENTS, self.events.0.address() | ONE_PAGE);
        write64(self.base, EVENTS_READ, 0);
        write64(self.base, EVENTS_END, 0);
        self.read = 0;
        write64(self.base, CONTROL, read64(self.base, CONTROL) | 1 << 2);
    }
    /// See who was caught, of the devices with a driver.
    fn read_events(&mut self, busy: &[(Device, u64)]) {
        let end = read64(self.base, EVENTS_END) % PAGE as u64;
        while self.read != end {
            let event = self.events.get(self.read);
            // Some units say that there is one before they have written it. Look again next time.
            if event == 0 {
                break;
            }
            self.events.put(self.read, 0);
            self.read = (self.read + 16) % PAGE as u64;
            let device = Device(event as u16);
            // 5 to 7 aren't about what a device did.
            if matches!(event >> 60, 1..=4 | 8) && busy.iter().any(|b| b.0 == device) && !self.strayed.contains(&device) {
                self.strayed.push(device);
            }
        }
        write64(self.base, EVENTS_READ, self.read);
        // It was full, and the unit has stopped writing.
        if read64(self.base, STATE) & 1 == 1 {
            write64(self.base, CONTROL, read64(self.base, CONTROL) & !(1 << 2));
            wait(|| read64(self.base, STATE) >> 3 & 1 == 0);
            self.start_events();
        }
    }
    /// Forget what devices did that have no driver any more, so that the next driver isn't blamed for it.
    pub fn settle(&mut self, busy: &[(Device, u64)]) {
        self.read_events(busy);
        self.strayed.retain(|s| busy.iter().any(|b| b.0 == *s));
    }
    /// The next device that was caught.
    pub fn fault(&mut self, busy: &[(Device, u64)]) -> Option<Device> {
        self.read_events(busy);
        self.strayed.pop()
    }
}
