//! Address spaces: what each container can see of memory.
extern crate alloc;
use crate::{iommu::{AttachError, Attached}, memory::{Frame, PAGE}, pci::Device, Global};
use alloc::{collections::{BTreeMap, BTreeSet}, vec::Vec};

const PRESENT: u64 = 1;
const WRITE: u64 = 1 << 1;
const USER: u64 = 1 << 2;
const UNCACHED: u64 = 1 << 4;
const HUGE: u64 = 1 << 7;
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

/// One container's memory. Dropping it frees every page.
pub struct Space {
    /// First, so that it is dropped first: a device must be cut off before the
    /// pages that it uses are freed.
    device: Option<Attached>,
    /// Pages that are a device's registers, not memory.
    registers: BTreeSet<u64>,
    root: Frame,
    tables: Vec<Frame>,
    pages: BTreeMap<u64, (Frame, Access)>,
}
impl Space {
    pub fn new() -> Option<Space> {
        let mut root = Frame::new()?;
        // The kernel's own memory stays mapped, but without USER, so an app
        // that touches it faults.
        KERNEL_ROOT.with(|k| root.bytes_mut().copy_from_slice(k.as_ref().expect("booted").bytes()));
        Some(Space { device: None, registers: BTreeSet::new(), root, tables: Vec::new(), pages: BTreeMap::new() })
    }
    pub(crate) fn root(&self) -> u64 {
        self.root.address()
    }
    /// Pages in use, including the tables that describe them, and a device's registers.
    pub fn size(&self) -> usize {
        1 + self.tables.len() + self.pages.len() + self.registers.len()
    }

    pub fn map(&mut self, at: u64, frame: Frame, access: Access) -> Result<(), MapError> {
        let entry = self.entry(at)?;
        // SAFETY: an entry of our own table that is still empty.
        unsafe { entry.write(frame.address() | PRESENT | USER | access.bits()) };
        self.pages.insert(at, (frame, access));
        Ok(())
    }
    /// The empty table entry for a page.
    fn entry(&mut self, at: u64) -> Result<*mut u64, MapError> {
        let taken = self.pages.contains_key(&at) || self.registers.contains(&at);
        if at % PAGE as u64 != 0 || !(USER_START..USER_END).contains(&at) || taken {
            return Err(MapError::BadAddress);
        }
        let mut table = self.root.address();
        for level in (1..=3).rev() {
            // SAFETY: `table` is one of our own tables, and the index is below 512.
            let entry = unsafe { &mut *(table as *mut u64).add(index(at, level)) };
            if *entry & PRESENT == 0 {
                let new = Frame::new().ok_or(MapError::NoMemory)?;
                *entry = new.address() | PRESENT | WRITE | USER;
                self.tables.push(new);
            }
            table = *entry & ADDRESS;
        }
        Ok((table as *mut u64).wrapping_add(index(at, 0)))
    }

    /// Put a device in this container's hands. Only one, and only one at a time.
    pub fn attach(&mut self, device: Device) -> Result<(), AttachError> {
        match &self.device {
            Some(d) if d.device == device => Ok(()),
            Some(_) => Err(AttachError::InUse),
            None => {
                self.device = Some(Attached::new(device)?);
                Ok(())
            }
        }
    }
    pub fn device(&self) -> Option<Device> {
        self.device.as_ref().map(|d| d.device)
    }
    /// Map a group of the attached device's registers, unless they take more than `room`
    /// pages. Returns how many bytes there are.
    pub fn map_registers(&mut self, at: u64, number: u8, room: usize) -> Result<u64, MapError> {
        const MOST: u64 = 1 << 20;
        let (start, length) = self.device.as_ref().and_then(|d| d.device.registers(number)).ok_or(MapError::BadAddress)?;
        // Smaller groups may share their page with another device's.
        if length < PAGE as u64 || length > MOST || start >> 52 != 0 {
            return Err(MapError::BadAddress);
        }
        if length > (room * PAGE) as u64 {
            return Err(MapError::NoMemory);
        }
        for offset in (0..length).step_by(PAGE) {
            let entry = self.entry(at + offset)?;
            // SAFETY: an empty entry of our own. The address is the device's, so no
            // memory of anyone's is there.
            unsafe { entry.write((start + offset) | PRESENT | USER | WRITE | NO_EXECUTE | UNCACHED) };
            self.registers.insert(at + offset);
        }
        Ok(length)
    }
    /// Let the attached device use a page of this container's memory. Returns the
    /// address by which the device knows it.
    pub fn share(&mut self, at: u64) -> Result<u64, AttachError> {
        let (Some(device), Some((frame, Access::Write))) = (&mut self.device, self.pages.get(&at)) else {
            return Err(AttachError::NoMemory);
        };
        device.share(frame)
    }

    /// Copy out of the container. The kernel never follows an app's pointer
    /// itself: it looks up each page here.
    pub fn read(&self, at: u64, out: &mut [u8]) -> Result<(), OutsideContainer> {
        let mut done = 0;
        while done < out.len() {
            let here = at.checked_add(done as u64).ok_or(OutsideContainer)?;
            let offset = here as usize % PAGE;
            let (frame, _) = self.pages.get(&(here - offset as u64)).ok_or(OutsideContainer)?;
            let n = (PAGE - offset).min(out.len() - done);
            out[done..done + n].copy_from_slice(&frame.bytes()[offset..offset + n]);
            done += n;
        }
        Ok(())
    }
    /// Copy from one container straight into another. Says which of the two was wrong.
    pub fn copy(from: &Space, at: u64, to: &mut Space, put: u64, length: usize) -> Result<(), Wrong> {
        let mut done = 0;
        while done < length {
            let here = at.checked_add(done as u64).ok_or(Wrong::From)?;
            // Up to the end of the page that it comes from.
            let offset = here as usize % PAGE;
            let (frame, _) = from.pages.get(&(here - offset as u64)).ok_or(Wrong::From)?;
            let n = (PAGE - offset).min(length - done);
            let put = put.checked_add(done as u64).ok_or(Wrong::To)?;
            to.write(put, &frame.bytes()[offset..offset + n]).map_err(|_| Wrong::To)?;
            done += n;
        }
        Ok(())
    }
    /// Copy into the container, to places that it could write to itself.
    pub fn write(&mut self, at: u64, data: &[u8]) -> Result<(), OutsideContainer> {
        let mut done = 0;
        while done < data.len() {
            let here = at.checked_add(done as u64).ok_or(OutsideContainer)?;
            let offset = here as usize % PAGE;
            let (frame, access) = self.pages.get_mut(&(here - offset as u64)).ok_or(OutsideContainer)?;
            if *access != Access::Write {
                return Err(OutsideContainer);
            }
            let n = (PAGE - offset).min(data.len() - done);
            frame.bytes_mut()[offset..offset + n].copy_from_slice(&data[done..done + n]);
            done += n;
        }
        Ok(())
    }
}

static KERNEL_ROOT: Global<Option<Frame>> = Global::new(None);

pub(crate) fn kernel_root() -> u64 {
    KERNEL_ROOT.with(|k| k.as_ref().expect("booted").address())
}

/// Builds the kernel's own map: memory appears at its physical address.
pub(crate) struct KernelMap(Frame);
#[derive(Clone, Copy)]
pub(crate) enum KernelAccess { None, Read, Write, Execute, Device, Firmware }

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
    /// Change how single pages may be used, splitting big pages where needed.
    pub fn protect(&mut self, start: u64, end: u64, access: KernelAccess) {
        let bits = match access {
            KernelAccess::None => 0,
            KernelAccess::Read => PRESENT | NO_EXECUTE,
            KernelAccess::Write => PRESENT | WRITE | NO_EXECUTE,
            KernelAccess::Execute => PRESENT,
            KernelAccess::Device => PRESENT | WRITE | NO_EXECUTE | UNCACHED,
            KernelAccess::Firmware => PRESENT | WRITE,
        };
        self.add(start, end);
        let mut at = start / PAGE as u64 * PAGE as u64;
        while at < end {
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
            // SAFETY: the entry now names a table of small pages.
            unsafe {
                ((*entry & ADDRESS) as *mut u64).add(index(at, 0)).write(if bits == 0 { 0 } else { at | bits })
            };
            at += PAGE as u64;
        }
    }
    pub fn finish(self) -> u64 {
        let root = self.0.address();
        KERNEL_ROOT.with(|k| *k = Some(self.0));
        root
    }
}
