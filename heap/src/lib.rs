//! A small memory allocator, used by the kernel and by every app.
//!
//! Which memory is given out, and how the free blocks are kept in order, is up to the crate
//! `blocks`, which has no unsafe code and is proved with Rattle. What is left here is what Rattle
//! can't do in Cairn yet: reading and writing the free memory in which the list is kept.
#![cfg_attr(not(test), no_std)]

use blocks::{Blocks, Memory, Node};
use core::{alloc::Layout, ptr};

/// The free memory of one `Heap`. Only `Blocks` uses it. It is proved that it asks for nothing but
/// multiples of 16 at which the 16 bytes are free, or are just being given back.
struct Free;

// What `blocks` counts with, and what the proof goes by.
const _: () = assert!(size_of::<Node>() == blocks::UNIT && align_of::<Node>() <= blocks::UNIT);

impl Memory for Free {
    #[inline]
    fn read(&self, at: usize) -> Node {
        // SAFETY: free memory, which the `Heap` owns, and a node was written there before.
        unsafe { (at as *const Node).read() }
    }
    #[inline]
    fn write(&mut self, at: usize, node: Node) {
        // SAFETY: free memory, which the `Heap` owns. It is 16 bytes at a multiple of 16.
        unsafe { (at as *mut Node).write(node) }
    }
}

pub struct Heap {
    blocks: Blocks,
    memory: Free,
}

impl Heap {
    pub const fn new() -> Self {
        Self { blocks: Blocks::new(), memory: Free }
    }
    pub fn free_bytes(&self) -> usize {
        self.blocks.free
    }

    /// Give the heap more memory.
    /// # Safety
    /// The range must be valid, unused, and never touched again by the caller.
    pub unsafe fn add(&mut self, start: usize, size: usize) {
        self.blocks.add(&mut self.memory, start, size);
    }

    pub fn allocate(&mut self, layout: Layout) -> *mut u8 {
        match self.blocks.allocate(&mut self.memory, layout.size(), layout.align()) {
            Some(at) => at as *mut u8,
            None => ptr::null_mut(),
        }
    }

    /// # Safety
    /// `at` must come from `allocate` with the same layout, and be freed once.
    pub unsafe fn free(&mut self, at: *mut u8, layout: Layout) {
        self.blocks.release(&mut self.memory, at as usize, layout.size());
    }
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
        assert_eq!(heap.memory.read(heap.blocks.first), Node { size: SIZE, next: 0 });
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
