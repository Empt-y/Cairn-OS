//! Address spaces: what each container can see of memory.
use crate::{iommu::{AttachError, Attached}, memory::{Frame, PAGE}, pci::Device, Global};
use core::arch::asm;

const PRESENT: u64 = 1;
const WRITE: u64 = 1 << 1;
const USER: u64 = 1 << 2;
const UNCACHED: u64 = 1 << 4;
const HUGE: u64 = 1 << 7;
/// A bit that the processor leaves to us: this page is memory that the container owns, and
/// not a device's registers.
const OWNED: u64 = 1 << 9;
const NO_EXECUTE: u64 = 1 << 63;
const ADDRESS: u64 = 0x000F_FFFF_FFFF_F000;
const HUGE_PAGE: u64 = 2 << 20;

/// Containers live in the upper part of the lower half of the address space.
/// The kernel uses memory at its physical addresses, far below that.
pub const USER_START: u64 = 0x4000_0000_0000;
pub const USER_END: u64 = 0x7000_0000_0000;

/// There is no way to ask for memory that is both writable and executable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access { Read, Write, Execute }
impl Access {
    fn bits(self) -> u64 {
        match self {
            Access::Read => NO_EXECUTE,
            Access::Write => WRITE | NO_EXECUTE,
            Access::Execute => 0,
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum MapError { NoMemory, BadAddress }
#[derive(Debug)]
pub struct OutsideContainer;
#[derive(Debug, PartialEq, Eq)]
pub enum Wrong { From, To }

fn index(address: u64, level: u32) -> usize {
    (address >> (12 + 9 * level)) as usize & 511
}

/// One container's memory. Its page tables are the only record of it, so it costs the
/// kernel nothing that isn't counted here. Dropping it frees every page.
pub struct Space {
    device: Option<Attached>,
    root: Frame,
    /// Pages in use, with the tables that describe them and a device's registers.
    used: usize,
    limit: usize,
}
impl Space {
    /// A space for up to `limit` pages.
    pub fn new(limit: usize) -> Option<Space> {
        let mut root = Frame::new()?;
        // Of the kernel, only the way in is there, and that without USER.
        GATE_ROOT.with(|k| root.bytes_mut().copy_from_slice(k.as_ref().expect("booted").bytes()));
        Some(Space { device: None, root, used: 1, limit })
    }
    pub(crate) fn root(&self) -> u64 {
        self.root.address()
    }
    /// Pages in use, including the tables that describe them, and a device's registers.
    pub fn size(&self) -> usize {
        self.used + self.device.as_ref().map_or(0, Attached::size)
    }
    /// How many more pages it can be sure to get, with the tables that those need.
    pub fn room(&self) -> usize {
        let left = self.limit.saturating_sub(self.size());
        left.saturating_sub(left / 512 + 4)
    }
    /// Count one more page.
    fn spend(&mut self) -> Result<(), MapError> {
        if self.size() >= self.limit {
            return Err(MapError::NoMemory);
        }
        self.used += 1;
        Ok(())
    }

    pub fn map(&mut self, at: u64, frame: Frame, access: Access) -> Result<(), MapError> {
        let entry = self.entry(at)?;
        self.spend()?;
        // SAFETY: an entry of our own table that is still empty. It owns the page from now on.
        unsafe { entry.write(frame.address() | PRESENT | USER | OWNED | access.bits()) };
        core::mem::forget(frame);
        Ok(())
    }
    /// The empty table entry for a page.
    fn entry(&mut self, at: u64) -> Result<*mut u64, MapError> {
        if at % PAGE as u64 != 0 || !(USER_START..USER_END).contains(&at) {
            return Err(MapError::BadAddress);
        }
        let mut table = self.root.address();
        for level in (1..=3).rev() {
            // SAFETY: `table` is one of our own tables, and the index is below 512.
            let entry = unsafe { &mut *(table as *mut u64).add(index(at, level)) };
            if *entry & PRESENT == 0 {
                self.spend()?;
                let new = Frame::new().ok_or(MapError::NoMemory)?;
                *entry = new.address() | PRESENT | WRITE | USER;
                core::mem::forget(new); // the entry owns it
            }
            table = *entry & ADDRESS;
        }
        let entry = (table as *mut u64).wrapping_add(index(at, 0));
        // SAFETY: as above.
        if unsafe { entry.read() } & PRESENT != 0 { Err(MapError::BadAddress) } else { Ok(entry) }
    }
    /// The entry of the page that an address is in, if it is the container's own memory.
    fn find(&self, at: u64) -> Option<u64> {
        if !(USER_START..USER_END).contains(&at) {
            return None;
        }
        let mut table = self.root.address();
        for level in (0..=3).rev() {
            // SAFETY: `table` is one of our own tables, and the index is below 512.
            let entry = unsafe { (table as *const u64).add(index(at, level)).read() };
            if entry & PRESENT == 0 {
                return None;
            }
            if level == 0 {
                return (entry & OWNED != 0).then_some(entry);
            }
            table = entry & ADDRESS;
        }
        None
    }

    /// Put a device in this container's hands. Only one, and only one at a time.
    pub fn attach(&mut self, device: Device) -> Result<(), AttachError> {
        match &self.device {
            Some(d) if d.device == device => Ok(()),
            Some(_) => Err(AttachError::InUse),
            None if self.room() == 0 => Err(AttachError::NoMemory),
            None => {
                self.device = Some(Attached::new(device)?);
                Ok(())
            }
        }
    }
    pub fn device(&self) -> Option<Device> {
        self.device.as_ref().map(|d| d.device)
    }
    /// Let the attached device begin to use what is shared with it. A disk drive does so from the start.
    pub fn start_device(&mut self) -> Result<(), AttachError> {
        self.device.as_mut().ok_or(AttachError::NoProtection)?.start()
    }
    /// Whether what this device does is its driver's doing. Before it was started, it was the firmware's.
    pub fn answers_for(&self, device: Device) -> bool {
        self.device.as_ref().is_some_and(|d| d.started && d.device == device)
    }
    /// Map a group of the attached device's registers. Returns how many bytes there are.
    pub fn map_registers(&mut self, at: u64, number: u8) -> Result<u64, MapError> {
        const MOST: u64 = 1 << 20;
        let (start, length) = self.device.as_ref().and_then(|d| d.device.registers(number)).ok_or(MapError::BadAddress)?;
        // Smaller groups may share their page with another device's.
        if length < PAGE as u64 || length > MOST || start >> 52 != 0 {
            return Err(MapError::BadAddress);
        }
        if length > (self.room() * PAGE) as u64 {
            return Err(MapError::NoMemory);
        }
        for offset in (0..length).step_by(PAGE) {
            let entry = self.entry(at + offset)?;
            self.spend()?;
            // SAFETY: an empty entry of our own. The address is the device's, so no
            // memory of anyone's is there.
            unsafe { entry.write((start + offset) | PRESENT | USER | WRITE | NO_EXECUTE | UNCACHED) };
        }
        Ok(length)
    }
    /// Let the attached device use a page of this container's memory. Returns the
    /// address by which the device knows it.
    pub fn share(&mut self, at: u64) -> Result<u64, AttachError> {
        let entry = self.find(at).filter(|e| at % PAGE as u64 == 0 && e & WRITE != 0).ok_or(AttachError::NoMemory)?;
        if self.room() == 0 {
            return Err(AttachError::NoMemory);
        }
        self.device.as_mut().ok_or(AttachError::NoMemory)?.share(entry & ADDRESS)
    }

    /// Where the kernel finds an address of the container's, and how many of the `most` bytes
    /// from there on lie in the same page. The kernel never follows an app's pointer itself.
    fn part(&self, at: u64, done: usize, most: usize, access: Access) -> Result<(*mut u8, usize), OutsideContainer> {
        let here = at.checked_add(done as u64).ok_or(OutsideContainer)?;
        let entry = self.find(here).filter(|e| access != Access::Write || e & WRITE != 0).ok_or(OutsideContainer)?;
        let offset = here % PAGE as u64;
        Ok((((entry & ADDRESS) + offset) as *mut u8, (PAGE - offset as usize).min(most - done)))
    }
    /// Copy out of the container.
    pub fn read(&self, at: u64, out: &mut [u8]) -> Result<(), OutsideContainer> {
        let mut done = 0;
        while done < out.len() {
            let (from, n) = self.part(at, done, out.len(), Access::Read)?;
            // SAFETY: `part` found n bytes there, and `out` has room for them.
            unsafe { copy_bytes(from, out[done..].as_mut_ptr(), n) };
            done += n;
        }
        Ok(())
    }
    /// Copy into the container, to places that it could write to itself.
    pub fn write(&mut self, at: u64, data: &[u8]) -> Result<(), OutsideContainer> {
        self.put(at, data, Access::Write)
    }
    /// For loading an app, before it runs: copy to any of its pages.
    pub fn prepare(&mut self, at: u64, data: &[u8]) -> Result<(), OutsideContainer> {
        self.put(at, data, Access::Read)
    }
    fn put(&mut self, at: u64, data: &[u8], access: Access) -> Result<(), OutsideContainer> {
        let mut done = 0;
        while done < data.len() {
            let (to, n) = self.part(at, done, data.len(), access)?;
            // SAFETY: `part` found n bytes there, and `data` has that many left.
            unsafe { copy_bytes(data[done..].as_ptr(), to, n) };
            done += n;
        }
        Ok(())
    }
    /// Copy from one container straight into another. Says which of the two was wrong.
    pub fn copy(from: &Space, at: u64, to: &mut Space, put: u64, length: usize) -> Result<(), Wrong> {
        let mut done = 0;
        while done < length {
            let (source, n) = from.part(at, done, length, Access::Read).map_err(|_| Wrong::From)?;
            let (target, m) = to.part(put, done, length, Access::Write).map_err(|_| Wrong::To)?;
            // SAFETY: `part` found that many bytes in each. A page has one owner, so the two
            // don't overlap.
            unsafe { copy_bytes(source, target, n.min(m)) };
            done += n.min(m);
        }
        Ok(())
    }
}
impl Drop for Space {
    fn drop(&mut self) {
        // A device must be cut off before the pages that it uses are freed.
        self.device = None;
        /// # Safety
        /// The table must be a container's own, and never used again.
        unsafe fn free(table: u64, level: u32, entries: core::ops::Range<usize>) {
            for i in entries {
                // SAFETY: inside the table.
                let entry = unsafe { (table as *const u64).add(i).read() };
                if entry & PRESENT == 0 {
                    continue;
                }
                if level > 0 {
                    // SAFETY: its tables are its own too.
                    unsafe { free(entry & ADDRESS, level - 1, 0..512) };
                }
                if level > 0 || entry & OWNED != 0 {
                    // SAFETY: the entry owned it, and is gone with its table.
                    drop(unsafe { Frame::from_address(entry & ADDRESS) });
                }
            }
        }
        // SAFETY: the container is over. Outside this range, the root names the kernel's tables.
        unsafe { free(self.root.address(), 3, index(USER_START, 3)..index(USER_END - 1, 3) + 1) };
    }
}
/// In one instruction, so that the compiler assumes nothing about memory that a device may
/// be changing at the same time.
/// # Safety
/// Both must be good for `n` bytes, and not overlap.
unsafe fn copy_bytes(from: *const u8, to: *mut u8, n: usize) {
    // SAFETY: by our contract. The direction flag is always clear in the kernel.
    unsafe { asm!("rep movsb", inout("rcx") n => _, inout("rsi") from => _, inout("rdi") to => _, options(nostack, preserves_flags)) }
}

static KERNEL_ROOT: Global<Option<Frame>> = Global::new(None);
/// The part of the kernel's map that every container has: see `Gate` in cpu.rs.
static GATE_ROOT: Global<Option<Frame>> = Global::new(None);

pub(crate) fn kernel_root() -> u64 {
    KERNEL_ROOT.with(|k| k.as_ref().expect("booted").address())
}

/// Builds the kernel's own map: memory appears at its physical address.
pub(crate) struct KernelMap(Frame);
#[derive(Clone, Copy)]
pub(crate) enum KernelAccess { None, Read, Write, Execute, Device, Screen, Firmware }

impl KernelMap {
    pub fn new() -> Self {
        KernelMap(Frame::new().expect("memory for page tables"))
    }
    /// Kernel tables live for ever, so their frames are deliberately leaked.
    fn table(entry: &mut u64) -> u64 {
        if *entry & PRESENT == 0 {
            let new = Frame::new().expect("memory for page tables");
            *entry = new.address() | PRESENT | WRITE;
            core::mem::forget(new);
        }
        *entry & ADDRESS
    }
    /// Map everything in the range as ordinary data, in 2 MiB pages.
    pub fn add(&mut self, start: u64, end: u64) {
        let mut at = start / HUGE_PAGE * HUGE_PAGE;
        while at < end {
            assert!(index(at, 3) < index(USER_START, 3), "memory lies where containers go");
            let mut table = self.0.address();
            for level in [3, 2] {
                // SAFETY: our own table, index below 512.
                table = Self::table(unsafe { &mut *(table as *mut u64).add(index(at, level)) });
            }
            // SAFETY: as above.
            let entry = unsafe { &mut *(table as *mut u64).add(index(at, 1)) };
            if *entry & PRESENT == 0 {
                *entry = at | PRESENT | HUGE | WRITE | NO_EXECUTE;
            }
            at += HUGE_PAGE;
        }
    }
    /// The table entry of a single page, splitting a big page where needed.
    fn page(&mut self, at: u64) -> *mut u64 {
        assert!(index(at, 3) < index(USER_START, 3), "memory lies where containers go");
        let mut table = self.0.address();
        for level in [3, 2] {
            // SAFETY: our own table, index below 512.
            table = Self::table(unsafe { &mut *(table as *mut u64).add(index(at, level)) });
        }
        // SAFETY: as above.
        let entry = unsafe { &mut *(table as *mut u64).add(index(at, 1)) };
        if *entry & HUGE != 0 {
            let small = Frame::new().expect("memory for page tables");
            let base = *entry & ADDRESS;
            for i in 0..512 {
                // SAFETY: a fresh table of 512 entries.
                unsafe {
                    (small.address() as *mut u64).add(i as usize)
                        .write((base + i * PAGE as u64) | PRESENT | WRITE | NO_EXECUTE)
                };
            }
            *entry = small.address() | PRESENT | WRITE;
            core::mem::forget(small);
        }
        (Self::table(entry) as *mut u64).wrapping_add(index(at, 0))
    }
    /// Map single pages for one use, or change what they may be used for.
    pub fn protect(&mut self, start: u64, end: u64, access: KernelAccess) {
        let bits = match access {
            KernelAccess::None => 0,
            KernelAccess::Read => PRESENT | NO_EXECUTE,
            KernelAccess::Write => PRESENT | WRITE | NO_EXECUTE,
            KernelAccess::Execute => PRESENT,
            KernelAccess::Device => PRESENT | WRITE | NO_EXECUTE | UNCACHED,
            KernelAccess::Screen => PRESENT | WRITE | NO_EXECUTE | 1 << 7, // see `allow_write_combining`
            KernelAccess::Firmware => PRESENT | WRITE,
        };
        for at in (start / PAGE as u64 * PAGE as u64..end).step_by(PAGE) {
            // SAFETY: an entry of our own table.
            unsafe { self.page(at).write(if bits == 0 { 0 } else { at | bits }) };
        }
    }
    /// Make the tables that `wake_firmware` needs, as there may be no memory left for them then.
    pub fn prepare_firmware(&mut self) {
        for at in (0..4u64 << 30).step_by(1 << 30) {
            let mut table = self.0.address();
            for level in [3, 2] {
                // SAFETY: our own table, index below 512.
                table = Self::table(unsafe { &mut *(table as *mut u64).add(index(at, level)) });
            }
        }
    }
    /// Map all below 4 GB that isn't mapped yet, but for null pointers, as devices. To switch the
    /// computer off, firmware uses the chipset's registers there, and need not list them.
    pub fn wake_firmware(&mut self) {
        for at in (0..4u64 << 30).step_by(HUGE_PAGE as usize) {
            let mut table = self.0.address();
            for level in [3, 2] {
                // SAFETY: our own table, index below 512.
                table = Self::table(unsafe { &mut *(table as *mut u64).add(index(at, level)) });
            }
            // SAFETY: as above.
            let entry = unsafe { &mut *(table as *mut u64).add(index(at, 1)) };
            if *entry & PRESENT == 0 {
                *entry = at | PRESENT | HUGE | WRITE | NO_EXECUTE | UNCACHED;
            } else if *entry & HUGE == 0 {
                for i in 0..512 {
                    // SAFETY: as above, one level down.
                    let small = unsafe { &mut *((*entry & ADDRESS) as *mut u64).add(i) };
                    let page = at + (i * PAGE) as u64;
                    if *small & PRESENT == 0 && page != 0 {
                        *small = page | PRESENT | WRITE | NO_EXECUTE | UNCACHED;
                    }
                }
            }
        }
    }
    /// From now on, containers have this map and nothing else of the kernel's.
    pub fn finish_gate(self) {
        GATE_ROOT.with(|k| *k = Some(self.0));
    }
    /// Change the kernel's map while it is in use.
    pub fn change(f: impl FnOnce(&mut KernelMap)) {
        KERNEL_ROOT.with(|k| {
            let mut map = KernelMap(k.take().expect("booted"));
            f(&mut map);
            // SAFETY: the same map as before, but for what `f` changed. This makes the
            // processor forget what it remembers of it.
            unsafe { crate::cpu::write_cr3(map.0.address()) };
            *k = Some(map.0);
        });
    }
    pub fn finish(self) -> u64 {
        let root = self.0.address();
        KERNEL_ROOT.with(|k| *k = Some(self.0));
        root
    }
}
