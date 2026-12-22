//! A small memory allocator, used by the kernel and by every app.
//!
//! Free blocks form a list sorted by address, and neighbours are merged when
//! a block is freed. All sizes and addresses are multiples of 16 bytes.
#![cfg_attr(not(test), no_std)]

use core::{alloc::Layout, ptr};

const UNIT: usize = 16;

struct Free {
    size: usize,
    next: *mut Free,
}

pub struct Heap {
    first: *mut Free,
    free_bytes: usize,
}
// SAFETY: a Heap owns the memory its list describes.
unsafe impl Send for Heap {}

fn size_of(layout: Layout) -> Option<usize> {
    layout.size().max(1).checked_next_multiple_of(UNIT)
}

impl Heap {
    pub const fn new() -> Self {
        Self { first: ptr::null_mut(), free_bytes: 0 }
    }
    pub fn free_bytes(&self) -> usize {
        self.free_bytes
    }

    /// Give the heap more memory.
    /// # Safety
    /// The range must be valid, unused, and never touched again by the caller.
    pub unsafe fn add(&mut self, start: usize, size: usize) {
        let aligned = start.next_multiple_of(UNIT);
        let size = size.saturating_sub(aligned - start) / UNIT * UNIT;
        if size >= UNIT {
            self.insert(aligned, size);
        }
    }

    pub fn allocate(&mut self, layout: Layout) -> *mut u8 {
        let Some(size) = size_of(layout) else { return ptr::null_mut() };
        let align = layout.align().max(UNIT);
        let mut link: *mut *mut Free = &mut self.first;
        // SAFETY: every node in the list is a free block that we own.
        unsafe {
            while !(*link).is_null() {
                let block = *link;
                let (start, end) = (block as usize, block as usize + (*block).size);
                let at = start.next_multiple_of(align);
                if at.checked_add(size).is_some_and(|stop| stop <= end) {
                    let after = at + size;
                    let mut rest = (*block).next;
                    if after < end {
                        rest = write(after, end - after, rest);
                    }
                    *link = if at > start { write(start, at - start, rest) } else { rest };
                    self.free_bytes -= size;
                    return at as *mut u8;
                }
                link = &mut (*block).next;
            }
        }
        ptr::null_mut()
    }

    /// # Safety
    /// `at` must come from `allocate` with the same layout, and be freed once.
    pub unsafe fn free(&mut self, at: *mut u8, layout: Layout) {
        if let Some(size) = size_of(layout) {
            self.insert(at as usize, size);
        }
    }

    unsafe fn insert(&mut self, start: usize, size: usize) {
        self.free_bytes += size;
        let mut before: *mut Free = ptr::null_mut();
        let mut after = self.first;
        while !after.is_null() && (after as usize) < start {
            before = after;
            after = (*after).next;
        }
        let mut block = write(start, size, after);
        if !after.is_null() && start + size == after as usize {
            block = write(start, size + (*after).size, (*after).next);
        }
        if before.is_null() {
            self.first = block;
        } else if before as usize + (*before).size == start {
            (*before).size += (*block).size;
            (*before).next = (*block).next;
        } else {
            (*before).next = block;
        }
    }
}

unsafe fn write(at: usize, size: usize, next: *mut Free) -> *mut Free {
    let node = at as *mut Free;
    node.write(Free { size, next });
    node
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Many random allocations and frees: blocks never overlap, are aligned,
    /// keep their contents, and all memory comes back as one block.
    #[test]
    fn random_use() {
        const SIZE: usize = 1 << 20;
        let mut memory = vec![0u128; SIZE / 16];
        let mut heap = Heap::new();
        unsafe { heap.add(memory.as_mut_ptr() as usize, SIZE) };
        let mut seed = 12345u64;
        let mut random = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % n
        };
        let mut live: Vec<(*mut u8, Layout, u8)> = vec![];
        for step in 0..200_000 {
            if live.is_empty() || random(100) < 52 {
                let layout = Layout::from_size_align(random(3000), 1 << random(10)).unwrap();
                let at = heap.allocate(layout);
                if at.is_null() {
                    continue;
                }
                assert_eq!(at as usize % layout.align(), 0);
                unsafe { at.write_bytes(step as u8, layout.size()) };
                live.push((at, layout, step as u8));
            } else {
                let (at, layout, tag) = live.swap_remove(random(live.len()));
                let bytes = unsafe { core::slice::from_raw_parts(at, layout.size()) };
                assert!(bytes.iter().all(|b| *b == tag), "another block wrote here");
                unsafe { heap.free(at, layout) };
            }
        }
        for (at, layout, _) in live {
            unsafe { heap.free(at, layout) };
        }
        assert_eq!(heap.free_bytes(), SIZE);
        unsafe { assert!((*heap.first).size == SIZE && (*heap.first).next.is_null()) };
    }

    /// The requests that the Rattle version replays, in rattle/heap/src/main.rt.
    /// Prints a digest of the addresses, which `rattle/compare.sh` passes on to it.
    #[test]
    fn digest_for_rattle() {
        const START: usize = 1 << 20;
        const SIZE: usize = 1 << 18;
        let layout = Layout::from_size_align(SIZE, START).unwrap();
        let memory = unsafe { std::alloc::alloc(layout) } as usize;
        let mut heap = Heap::new();
        unsafe { heap.add(memory, SIZE) };
        let mut seed = 12345u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut live = [None; 100];
        let (mut sum, mut refused) = (0xCBF2_9CE4_8422_2325u64, 0);
        for _ in 0..20_000 {
            let place = (next() % 100) as usize;
            if let Some((at, layout)) = live[place].take() {
                unsafe { heap.free(at, layout) };
            } else {
                let size = (next() % 3000) as usize;
                let layout = Layout::from_size_align(size, 1 << (next() % 10)).unwrap();
                let at = heap.allocate(layout);
                let known_as = if at.is_null() { 0 } else { at as usize - memory + START };
                sum = (sum ^ known_as as u64).wrapping_mul(0x100_0000_01B3);
                refused += at.is_null() as u32;
                live[place] = (!at.is_null()).then_some((at, layout));
            }
        }
        for (at, layout) in live.into_iter().flatten() {
            unsafe { heap.free(at, layout) };
        }
        assert_eq!(heap.free_bytes(), SIZE);
        println!("digest {sum} refused {refused}");
        unsafe { std::alloc::dealloc(memory as *mut u8, layout) };
    }
}
