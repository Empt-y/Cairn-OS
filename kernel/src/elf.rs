//! Loads an app into a new address space. All decisions are in the crate `elf`, which is proved with
//! Rattle. This is the memory that it works on, and it holds to what is claimed of `elf::Memory`.
use elf::{Access, LoadError, Memory};
use hal::{Frame, MapError, Space};

/// The app's memory. `elf` counts from its first page, and `Space` checks every address again.
struct App<'a> { base: u64, space: &'a mut Space }
impl App<'_> {
    fn place(&self, at: u64) -> Result<u64, LoadError> {
        self.base.checked_add(at).ok_or(LoadError::NotAnApp)
    }
}
impl Memory for App<'_> {
    fn map(&mut self, page: u64, access: Access) -> Result<(), LoadError> {
        let access = match access {
            Access::Read => hal::Access::Read,
            Access::Write => hal::Access::Write,
            Access::Execute => hal::Access::Execute,
        };
        let frame = Frame::new().ok_or(LoadError::NoMemory)?;
        self.space.map(self.place(page)?, frame, access).map_err(|e| match e {
            MapError::NoMemory => LoadError::NoMemory,
            MapError::BadAddress => LoadError::NotAnApp, // two parts share a page
        })
    }
    fn copy(&mut self, at: u64, data: &[u8]) -> Result<(), LoadError> {
        self.space.prepare(self.place(at)?, data).map_err(|_| LoadError::NotAnApp)
    }
    fn read(&self, at: u64) -> Result<u64, LoadError> {
        let mut value = [0; 8];
        self.space.read(self.place(at)?, &mut value).map_err(|_| LoadError::NotAnApp)?;
        Ok(u64::from_le_bytes(value))
    }
    fn write(&mut self, at: u64, value: u64) -> Result<(), LoadError> {
        self.copy(at, &value.to_le_bytes())
    }
}

/// Load `file` at `base`, and return where it starts. The base is chosen at random for each run, so
/// an attacker can't know where anything is.
pub fn load(file: &[u8], base: u64, space: &mut Space) -> Result<u64, LoadError> {
    elf::load(file, base, &mut App { base, space })
}
