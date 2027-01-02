//! Loads an app into the memory of a new container.
//!
//! App files aren't trusted. Every number in them is checked, and it is proved that no file can make
//! this panic, run for ever or reach outside of the app's own memory. Like `lines`, it is plainer
//! than usual Rust, so that Rattle can prove things about the same source.
#![cfg_attr(not(test), no_std)]

pub const PAGE: u64 = 4096;
/// An app is at most this long, from its first page to its last: 1 GB.
pub const MOST: u64 = 1073741824;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    NotAnApp,
    NoMemory,
}

/// What an app may do with a page. None can be both written and executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    Execute,
}

/// The app's own memory. Addresses in it start at 0 and are below `MOST`. What is claimed here isn't
/// proved: whoever implements it has to see to it. `pages` stands for the pages that are there.
pub trait Memory {
    //@ ghost pages: { Self → ℕ → types.Access → Type 0 };

    /// Put an empty page there, which fails if there is one already.
    fn map(&mut self, page: u64, access: Access) -> Result<(), LoadError>
        //@ requires { (page % 4096 ≡ 0) × (page + 4096 ≤ 1073741824) }
        //@ ensures new { (p : ℕ) (a : types.Access) → pages self.new p a → pages self.old p a ⊎ ((p ≡ page) × (a ≡ access) × ((b : types.Access) → pages self.old page b → ⊥)) }
        //@ ensures old { (p : ℕ) (a : types.Access) → pages self.old p a → pages self.new p a }
        //@ ensures there { result ≡ Ok tt → pages self.new page access }
    ;
    /// Copy this to an address. Fails if there is no memory for all of it.
    fn copy(&mut self, at: u64, data: &[u8]) -> Result<(), LoadError>
        //@ requires { at + length data.now ≤ 1073741824 }
        //@ ensures { (p : ℕ) (a : types.Access) → (pages self.new p a → pages self.old p a) × (pages self.old p a → pages self.new p a) }
    ;
    /// The 8 bytes at an address, as a number.
    fn read(&self, at: u64) -> Result<u64, LoadError>
        //@ requires { at + 8 ≤ 1073741824 }
    ;
    fn write(&mut self, at: u64, value: u64) -> Result<(), LoadError>
        //@ requires { at + 8 ≤ 1073741824 }
        //@ ensures { (p : ℕ) (a : types.Access) → (pages self.new p a → pages self.old p a) × (pages self.old p a → pages self.new p a) }
    ;
}

/// Numbers in the file, with the lowest byte first.
fn one(file: &[u8], at: u64) -> Result<u64, LoadError>
    //@ ensures { (n : ℕ) → result ≡ Ok n → (n ≡ specs.one file.now at) × (n < 256) }
{
    match file.get(at as usize) {
        Some(byte) => Ok(*byte as u64),
        None => Err(LoadError::NotAnApp),
    }
}
fn two(file: &[u8], at: u64) -> Result<u64, LoadError>
    //@ ensures { (n : ℕ) → result ≡ Ok n → (n ≡ specs.two file.now at) × (n < 65536) }
{
    let Some(next) = at.checked_add(1) else { return Err(LoadError::NotAnApp) };
    let (low, high) = (one(file, at)?, one(file, next)?);
    Ok(low + high * 256)
}
fn four(file: &[u8], at: u64) -> Result<u64, LoadError>
    //@ ensures { (n : ℕ) → result ≡ Ok n → (n ≡ specs.four file.now at) × (n < 4294967296) }
{
    let Some(next) = at.checked_add(2) else { return Err(LoadError::NotAnApp) };
    let (low, high) = (two(file, at)?, two(file, next)?);
    Ok(low + high * 65536)
}
fn eight(file: &[u8], at: u64) -> Result<u64, LoadError>
    //@ ensures { (n : ℕ) → result ≡ Ok n → n ≡ specs.eight file.now at }
{
    let Some(next) = at.checked_add(4) else { return Err(LoadError::NotAnApp) };
    let (low, high) = (four(file, at)?, four(file, next)?);
    Ok(low + high * 4294967296)
}

/// Load `file`, and return where it starts. It will run with its memory at `base`, which is chosen
/// at random for each run, so that an attacker can't know where anything is.
pub fn load<M: Memory>(file: &[u8], base: u64, memory: &mut M) -> Result<u64, LoadError>
    //@ ensures pages { specs.OnlyParts file.now (M-Memory.pages memory.old) (M-Memory.pages memory.new) }
    //@ ensures single { specs.Single (M-Memory.pages memory.old) → specs.Single (M-Memory.pages memory.new) }
    //@ ensures start { (start : ℕ) → result ≡ Ok start → specs.StartsInCode file.now base (M-Memory.pages memory.new) start }
{
    // 64-bit, little-endian, position-independent, x86-64
    if two(file, 0)? != 0x457F || two(file, 2)? != 0x464C || two(file, 4)? != 0x0102 || two(file, 16)? != 3 || two(file, 18)? != 62 {
        return Err(LoadError::NotAnApp);
    }
    let table = eight(file, 32)?;
    let count = two(file, 56)?;
    if two(file, 54)? != 56 {
        return Err(LoadError::NotAnApp);
    }
    // The executable part, from its start to its end, and the table for what has to move.
    let mut code = (0, 0);
    let mut dynamic = (0, 0);
    let mut i = 0;
    while i < count {
        let Some(header) = table.checked_add(i * 56) else { return Err(LoadError::NotAnApp) };
        let kind = four(file, header)?;
        if kind == 1 {
            let (from, to, access) = part(file, header, memory)?;
            if let Access::Execute = access {
                if from < to {
                    code = (from, to);
                }
            }
        } else if kind == 2 {
            let (Some(at), Some(size)) = (header.checked_add(16), header.checked_add(40)) else { return Err(LoadError::NotAnApp) };
            dynamic = (eight(file, at)?, eight(file, size)?);
        }
        i += 1;
    }
    let (moves, bytes) = find_moves(memory, dynamic.0, dynamic.1)?;
    move_pointers(memory, base, moves, bytes)?;
    let entry = eight(file, 24)?;
    if entry < code.0 || entry >= code.1 {
        return Err(LoadError::NotAnApp);
    }
    let Some(start) = base.checked_add(entry) else { return Err(LoadError::NotAnApp) };
    Ok(start)
}

/// Load one part of the app. Gives its start and its end, which are the same if it is empty.
fn part<M: Memory>(file: &[u8], header: u64, memory: &mut M) -> Result<(u64, u64, Access), LoadError>
    //@ ensures pages { specs.OnlyPart file.now header (M-Memory.pages memory.old) (M-Memory.pages memory.new) }
    //@ ensures single { specs.Single (M-Memory.pages memory.old) → specs.Single (M-Memory.pages memory.new) }
    //@ ensures kept { specs.Kept (M-Memory.pages memory.old) (M-Memory.pages memory.new) }
    //@ ensures whole { (from to : ℕ) (access : types.Access) → result ≡ Ok (from, to, access) → from < to → specs.IsPartAt file.now header from (to - from) access × specs.HasPart (M-Memory.pages memory.new) from (to - from) access }
{
    // Nothing that the numbers below are read from lies behind this.
    let Some(last) = header.checked_add(40) else { return Err(LoadError::NotAnApp) };
    let flags = four(file, header + 4)?;
    let offset = eight(file, header + 8)?;
    let at = eight(file, header + 16)?;
    let in_file = eight(file, header + 32)?;
    let in_memory = eight(file, last)?;
    if in_memory == 0 {
        return Ok((0, 0, Access::Read));
    }
    let access = match flags % 4 {
        0 => Access::Read,
        1 => Access::Execute,
        2 => Access::Write,
        _ => return Err(LoadError::NotAnApp), // writable and executable
    };
    let Some(end) = at.checked_add(in_memory) else { return Err(LoadError::NotAnApp) };
    if end > MOST {
        return Err(LoadError::NotAnApp);
    }
    map_pages(memory, at, end, access)?;
    let length = if in_file < in_memory { in_file } else { in_memory };
    let Some(stop) = offset.checked_add(length) else { return Err(LoadError::NotAnApp) };
    let Some(data) = file.get(offset as usize..stop as usize) else { return Err(LoadError::NotAnApp) };
    memory.copy(at, data)?;
    Ok((at, end, access))
}

/// All pages that have some of the bytes from `at` to `end`.
fn map_pages<M: Memory>(memory: &mut M, at: u64, end: u64, access: Access) -> Result<(), LoadError>
    //@ requires { (at < end) × (end ≤ 1073741824) }
    //@ ensures pages { (p : ℕ) (a : types.Access) → M-Memory.pages memory.new p a → M-Memory.pages memory.old p a ⊎ ((a ≡ access) × specs.Touches p at (end - at)) }
    //@ ensures single { specs.Single (M-Memory.pages memory.old) → specs.Single (M-Memory.pages memory.new) }
    //@ ensures kept { specs.Kept (M-Memory.pages memory.old) (M-Memory.pages memory.new) }
    //@ ensures whole { result ≡ Ok tt → specs.HasPart (M-Memory.pages memory.new) at (end - at) access }
{
    let mut page = at / PAGE;
    while page * PAGE < end {
        memory.map(page * PAGE, access)?;
        page += 1;
    }
    Ok(())
}

/// Where the list of pointers in the app is that have to move with it, and how long it is.
fn find_moves<M: Memory>(memory: &M, at: u64, size: u64) -> Result<(u64, u64), LoadError> {
    let mut moves = 0;
    let mut bytes = 0;
    let mut i = 0;
    while i < size / 16 {
        let Some(entry) = at.checked_add(i * 16) else { return Err(LoadError::NotAnApp) };
        if entry > MOST - 16 {
            return Err(LoadError::NotAnApp);
        }
        let value = memory.read(entry + 8)?;
        let what = memory.read(entry)?;
        if what == 0 {
            return Ok((moves, bytes));
        } else if what == 7 {
            moves = value;
        } else if what == 8 {
            bytes = value;
        }
        i += 1;
    }
    Ok((moves, bytes))
}
fn move_pointers<M: Memory>(memory: &mut M, base: u64, moves: u64, bytes: u64) -> Result<(), LoadError>
    //@ ensures { specs.Kept (M-Memory.pages memory.old) (M-Memory.pages memory.new) × specs.Kept (M-Memory.pages memory.new) (M-Memory.pages memory.old) }
{
    let mut i = 0;
    while i < bytes / 24 {
        let Some(entry) = moves.checked_add(i * 24) else { return Err(LoadError::NotAnApp) };
        if entry > MOST - 24 {
            return Err(LoadError::NotAnApp);
        }
        // The only kind that a self-contained app has.
        if memory.read(entry + 8)? != 8 {
            return Err(LoadError::NotAnApp);
        }
        let pointer = base.wrapping_add(memory.read(entry + 16)?);
        let place = memory.read(entry)?;
        if place > MOST - 8 {
            return Err(LoadError::NotAnApp);
        }
        memory.write(place, pointer)?;
        i += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, vec::Vec};

    /// Keeps the app's pages, and insists on what `Memory` asks of whoever uses it.
    #[derive(Default)]
    struct Pages {
        pages: BTreeMap<u64, (Access, Vec<u8>)>,
        most: usize,
    }
    impl Pages {
        fn byte(&mut self, at: u64) -> Option<&mut u8> {
            self.pages.get_mut(&(at / PAGE * PAGE)).map(|p| &mut p.1[(at % PAGE) as usize])
        }
    }
    impl Memory for Pages {
        fn map(&mut self, page: u64, access: Access) -> Result<(), LoadError> {
            assert!(page % PAGE == 0 && page + PAGE <= MOST);
            if self.pages.len() == self.most {
                return Err(LoadError::NoMemory);
            }
            if self.pages.contains_key(&page) {
                return Err(LoadError::NotAnApp);
            }
            self.pages.insert(page, (access, vec![0; PAGE as usize]));
            Ok(())
        }
        fn copy(&mut self, at: u64, data: &[u8]) -> Result<(), LoadError> {
            assert!(at + data.len() as u64 <= MOST);
            for (i, b) in data.iter().enumerate() {
                *self.byte(at + i as u64).ok_or(LoadError::NotAnApp)? = *b;
            }
            Ok(())
        }
        fn read(&self, at: u64) -> Result<u64, LoadError> {
            assert!(at + 8 <= MOST);
            (0..8).rev().try_fold(0, |n, i| {
                let page = self.pages.get(&((at + i) / PAGE * PAGE)).ok_or(LoadError::NotAnApp)?;
                Ok(n << 8 | page.1[((at + i) % PAGE) as usize] as u64)
            })
        }
        fn write(&mut self, at: u64, value: u64) -> Result<(), LoadError> {
            assert!(at + 8 <= MOST);
            self.copy(at, &value.to_le_bytes())
        }
    }

    fn put(file: &mut [u8], at: usize, value: u64, size: usize) {
        file[at..at + size].copy_from_slice(&value.to_le_bytes()[..size]);
    }
    const BASE: u64 = 0x4000_0123_4000;
    /// An app with code, data that is longer in memory than in the file, and one pointer to move.
    fn app() -> Vec<u8> {
        let mut file = vec![0; 0x400];
        file[..6].copy_from_slice(b"\x7FELF\x02\x01");
        for (at, value, size) in [(16, 3, 2), (18, 62, 2), (24, 0x1010, 8), (32, 64, 8), (54, 56, 2), (56, 3, 2)] {
            put(&mut file, at, value, size);
        }
        // kind, flags, offset, address, length in the file, length in memory
        for (i, part) in [(1, 5, 0x200, 0x1000, 0x40, 0x40), (1, 6, 0x240, 0x2F00, 0x100, 0x1800), (2, 6, 0, 0x2F00, 0x40, 0x40)].into_iter().enumerate() {
            let at = 64 + i * 56;
            put(&mut file, at, part.0, 4);
            put(&mut file, at + 4, part.1, 4);
            for (to, value) in [(8, part.2), (16, part.3), (32, part.4), (40, part.5)] {
                put(&mut file, at + to, value, 8);
            }
        }
        file[0x200..0x240].fill(0xC3);
        // The list of what has to move, its length, the end. Behind it the one pointer, which is for 0x4000.
        for (i, value) in [7, 0x2F40, 8, 24, 0, 0, 0, 0, 0x4000, 8, 0x1020].into_iter().enumerate() {
            put(&mut file, 0x240 + i * 8, value, 8);
        }
        file
    }

    #[test]
    fn loads_an_app() {
        let mut memory = Pages { most: 100, ..Pages::default() };
        assert_eq!(load(&app(), BASE, &mut memory), Ok(BASE + 0x1010));
        let pages: Vec<_> = memory.pages.iter().map(|(at, p)| (*at, p.0)).collect();
        assert_eq!(pages, [(0x1000, Access::Execute), (0x2000, Access::Write), (0x3000, Access::Write), (0x4000, Access::Write)]);
        assert!((0x1000..0x1040).all(|at| *memory.byte(at).unwrap() == 0xC3) && *memory.byte(0x1040).unwrap() == 0);
        assert_eq!((memory.read(0x2F00), memory.read(0x2F58)), (Ok(7), Ok(0)));
        assert_eq!((memory.read(0x4000), memory.read(0x3FF8)), (Ok(BASE + 0x1020), Ok(0)));
        assert_eq!(load(&app(), BASE, &mut Pages { most: 3, ..Pages::default() }), Err(LoadError::NoMemory));
    }

    /// Numbers that lead out of the file or the app, overflow, overlap or ask for too much.
    #[test]
    fn refuses_bad_files() {
        let refused = |change: &[(usize, u64, usize)]| {
            let mut file = app();
            change.iter().for_each(|c| put(&mut file, c.0, c.1, c.2));
            assert_eq!(load(&file, BASE, &mut Pages { most: 100, ..Pages::default() }), Err(LoadError::NotAnApp), "{change:?}");
        };
        let (code, data) = (64, 64 + 56);
        for change in [
            (0, 0, 1), (4, 1, 1), (5, 2, 1), (16, 2, 2), (18, 3, 2), (54, 55, 2), (56, 30, 2), (32, u64::MAX, 8), (32, u64::MAX - 20, 8), // headers
            (code + 4, 7, 4), (code + 4, 4, 4), (code + 8, u64::MAX - 3, 8), (code + 8, 0x3F0, 8), // writable and executable, not executable, not in the file
            (code + 16, MOST - 0x20, 8), (code + 16, u64::MAX - 1, 8), (code + 40, u64::MAX, 8), (data + 16, 0x1800, 8), // outside, two in one page
            (24, 0xFFF, 8), (24, 0x1040, 8), (24, 0x2F00, 8), // starts outside of the code
            (0x248, u64::MAX - 7, 8), (0x248, MOST, 8), (0x258, u64::MAX, 8), (0x288, 1, 8), (0x280, MOST - 7, 8), (0x280, 0x9000, 8), (0x280, u64::MAX, 8), // pointers
            (data + 56 + 16, u64::MAX - 7, 8), (data + 56 + 16, MOST - 8, 8), (data + 56 + 16, 0x9000, 8),
        ] {
            refused(&[change]);
        }
        for length in 0..0x340 {
            assert!(load(&app()[..length], BASE, &mut Pages { most: 100, ..Pages::default() }).is_err());
        }
    }

    /// Whatever is changed in the file, `Pages` is only asked for what it may be.
    #[test]
    fn survives_damage() {
        let mut seed = 12345u64;
        let mut random = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for _ in 0..100_000 {
            let mut file = app();
            for _ in 0..=random(3) {
                let value = [0, 1, 7, 8, 0x1000, 0x2FFF, MOST - 1, MOST, 1 << 63, u64::MAX, random(u64::MAX)][random(11) as usize];
                let size = [1, 2, 4, 8][random(4) as usize];
                put(&mut file, random(0x2A0) as usize, value, size);
            }
            let mut memory = Pages { most: 20, ..Pages::default() };
            if let Ok(start) = load(&file, BASE, &mut memory) {
                assert!(memory.pages[&((start - BASE) / PAGE * PAGE)].0 == Access::Execute);
            }
        }
    }
}
