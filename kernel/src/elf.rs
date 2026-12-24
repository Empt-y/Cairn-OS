//! Loads an app into a new address space.
//!
//! App files aren't trusted. Every number in them is checked, and since this is
//! safe Rust, a check that was missed stops at an error and not at a memory bug.
use hal::{Access, Frame, MapError, Space, PAGE};

const PAGE64: u64 = PAGE as u64;

#[derive(Debug)]
pub enum LoadError { NotAnApp, NoMemory }
use LoadError::*;

struct File<'a>(&'a [u8]);
impl File<'_> {
    fn number<const N: usize>(&self, at: u64) -> Result<u64, LoadError> {
        let start = usize::try_from(at).map_err(|_| NotAnApp)?;
        let bytes = self.0.get(start..start.checked_add(N).ok_or(NotAnApp)?).ok_or(NotAnApp)?;
        Ok(bytes.iter().rev().fold(0, |n, &b| n << 8 | b as u64))
    }
}

/// An app is at most this long, from its first page to its last.
const MOST: u64 = 1 << 30;

/// The app's memory. Addresses are within the app, and every one is checked by `Space`.
struct Target<'a> { base: u64, space: &'a mut Space }
impl Target<'_> {
    fn copy(&mut self, at: u64, data: &[u8]) -> Result<(), LoadError> {
        self.space.prepare(self.base.checked_add(at).ok_or(NotAnApp)?, data).map_err(|_| NotAnApp)
    }
    fn read(&self, at: u64) -> Result<u64, LoadError> {
        let mut value = [0; 8];
        self.space.read(self.base.checked_add(at).ok_or(NotAnApp)?, &mut value).map_err(|_| NotAnApp)?;
        Ok(u64::from_le_bytes(value))
    }
}

/// Load `file` at `base`, and return where it starts. The base is chosen at
/// random for each run, so an attacker can't know where anything is.
pub fn load(file: &[u8], base: u64, space: &mut Space) -> Result<u64, LoadError> {
    let f = File(file);
    // 64-bit, little-endian, position-independent, x86-64
    if file.get(..6) != Some(&[0x7F, b'E', b'L', b'F', 2, 1]) || f.number::<2>(16)? != 3 || f.number::<2>(18)? != 62 {
        return Err(NotAnApp);
    }
    let (table, count) = (f.number::<8>(32)?, f.number::<2>(56)?);
    if f.number::<2>(54)? != 56 {
        return Err(NotAnApp);
    }
    let mut target = Target { base, space };
    let mut code = 0..0;
    let mut dynamic = None;
    for i in 0..count {
        let header = table.checked_add(i * 56).ok_or(NotAnApp)?;
        let field = |n: u64| f.number::<8>(header.checked_add(n).ok_or(NotAnApp)?);
        let flags = f.number::<4>(header.checked_add(4).ok_or(NotAnApp)?)?;
        let (offset, at, in_file, in_memory) = (field(8)?, field(16)?, field(32)?, field(40)?);
        match f.number::<4>(header)? {
            1 if in_memory > 0 => {
                let access = match flags & 3 {
                    0 => Access::Read,
                    1 => Access::Execute,
                    2 => Access::Write,
                    _ => return Err(NotAnApp), // writable and executable
                };
                let end = at.checked_add(in_memory).filter(|e| *e <= MOST).ok_or(NotAnApp)?;
                for page in at / PAGE64..end.div_ceil(PAGE64) {
                    let frame = Frame::new().ok_or(NoMemory)?;
                    target.space.map(base + page * PAGE64, frame, access).map_err(|e| match e {
                        MapError::NoMemory => NoMemory,
                        MapError::BadAddress => NotAnApp, // two parts share a page
                    })?;
                }
                let start = usize::try_from(offset).map_err(|_| NotAnApp)?;
                let stop = start.checked_add(in_file.min(in_memory) as usize).ok_or(NotAnApp)?;
                target.copy(at, file.get(start..stop).ok_or(NotAnApp)?)?;
                if access == Access::Execute {
                    code = at..end;
                }
            }
            2 => dynamic = Some((at, in_memory)),
            _ => {}
        }
    }
    // Pointers inside the app have to move with it.
    if let Some((at, size)) = dynamic {
        let (mut moves, mut bytes) = (0, 0);
        for i in 0..size / 16 {
            let entry = at.checked_add(i * 16).ok_or(NotAnApp)?;
            let value = target.read(entry.checked_add(8).ok_or(NotAnApp)?)?;
            match target.read(entry)? {
                0 => break,
                7 => moves = value,
                8 => bytes = value,
                _ => {}
            }
        }
        for i in 0..bytes / 24 {
            let entry = i.checked_mul(24).and_then(|n| moves.checked_add(n)).filter(|e| *e < u64::MAX - 24).ok_or(NotAnApp)?;
            if target.read(entry + 8)? != 8 {
                return Err(NotAnApp); // the only kind that a self-contained app has
            }
            let pointer = base.wrapping_add(target.read(entry + 16)?);
            let place = target.read(entry)?;
            target.copy(place, &pointer.to_le_bytes())?;
        }
    }
    let entry = f.number::<8>(24)?;
    if !code.contains(&entry) {
        return Err(NotAnApp);
    }
    Ok(base + entry)
}
