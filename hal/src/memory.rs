//! Physical memory, handed out as pages that have exactly one owner.
use crate::Global;
use core::alloc::{GlobalAlloc, Layout};
use heap::Heap;

pub const PAGE: usize = 4096;
/// All that the kernel keeps for itself. Containers can't make it need more: what they use
/// is counted in pages, and the kernel's own lists have a fixed length.
const HEAP_BYTES: u64 = 4 << 20;

struct Frames {
    /// Ranges never handed out yet: (next, end).
    fresh: [(u64, u64); 256],
    /// Pages that came back. Each holds the address of the next.
    returned: u64,
    free: usize,
    total: usize,
}
static FRAMES: Global<Frames> =
    Global::new(Frames { fresh: [(0, 0); 256], returned: 0, free: 0, total: 0 });

/// One page of memory. It can't be copied, and dropping it gives it back, so
/// the compiler rules out using a page after it was freed or freeing it twice.
pub struct Frame(u64);

impl Frame {
    /// A zeroed page, so nothing leaks from its last owner.
    pub fn new() -> Option<Frame> {
        let at = FRAMES.with(|f| {
            let at = if f.returned != 0 {
                let at = f.returned;
                // SAFETY: a page in the list is unused and holds the next one's address.
                f.returned = unsafe { (at as *const u64).read() };
                at
            } else {
                let range = f.fresh.iter_mut().find(|r| r.0 < r.1)?;
                range.0 += PAGE as u64;
                range.0 - PAGE as u64
            };
            f.free -= 1;
            Some(at)
        })?;
        // SAFETY: the page is ours alone now, and all RAM is mapped at its own address.
        unsafe { (at as *mut u8).write_bytes(0, PAGE) };
        Some(Frame(at))
    }
    /// # Safety
    /// The page must have come from a Frame that was forgotten, and nobody else may own it.
    pub(crate) unsafe fn from_address(at: u64) -> Frame {
        Frame(at)
    }
    pub(crate) fn address(&self) -> u64 {
        self.0
    }
    pub fn bytes(&self) -> &[u8; PAGE] {
        // SAFETY: we own the page. At most the IOMMU looks at it as well, and that only reads. Where
        // it also writes, in `iommu/amd.rs`, this isn't used.
        unsafe { &*(self.0 as *const _) }
    }
    pub fn bytes_mut(&mut self) -> &mut [u8; PAGE] {
        // SAFETY: as above, and `&mut self` makes this the only reference.
        unsafe { &mut *(self.0 as *mut _) }
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        FRAMES.with(|f| {
            // SAFETY: the owner is gone, so the page is unused.
            unsafe { (self.0 as *mut u64).write(f.returned) };
            f.returned = self.0;
            f.free += 1;
        });
    }
}
pub fn free_frames() -> usize {
    FRAMES.with(|f| f.free)
}
pub fn total_frames() -> usize {
    FRAMES.with(|f| f.total)
}

/// Zeroed pages that follow each other, for the kernel to keep for good. Only early on are there many.
pub(crate) fn in_one_piece(bytes: u64) -> Option<u64> {
    let at = FRAMES.with(|f| {
        let range = f.fresh.iter_mut().find(|r| r.1.saturating_sub(r.0) >= bytes)?;
        range.0 += bytes;
        f.free -= (bytes / PAGE as u64) as usize;
        Some(range.0 - bytes)
    })?;
    // SAFETY: these pages are ours alone now, and all RAM is mapped at its own address.
    unsafe { (at as *mut u8).write_bytes(0, bytes as usize) };
    Some(at)
}

/// What is left of some memory without the parts that devices still need. Those must be in
/// order, and not touch each other.
pub(crate) fn without(all: (u64, u64), kept: &[(u64, u64)]) -> impl Iterator<Item = (u64, u64)> + Clone + '_ {
    let starts = core::iter::once(0).chain(kept.iter().map(|k| k.1));
    let ends = kept.iter().map(|k| k.0).chain(core::iter::once(u64::MAX));
    starts.zip(ends).map(move |(start, end)| (start.max(all.0), end.min(all.1))).filter(|r| r.0 < r.1)
}

/// # Safety
/// The ranges must be unused RAM, mapped at their own addresses. Call once.
pub(crate) unsafe fn init(ranges: impl Iterator<Item = (u64, u64)> + Clone) {
    let Some(largest) = ranges.clone().max_by_key(|r| r.1 - r.0) else { panic!("no memory") };
    // Only our own heap has to be in one piece. What the firmware used comes on top later.
    let all: u64 = ranges.clone().map(|r| r.1 - r.0).sum();
    assert!(largest.1 - largest.0 > 2 * HEAP_BYTES && all > 24 << 20, "at least 80 MB of memory is needed, and only {} MB are free", all >> 20);
    // SAFETY: unused RAM, by our own contract.
    unsafe { ALLOCATOR.0.with(|h| h.add(largest.0 as usize, HEAP_BYTES as usize)) };
    FRAMES.with(|f| {
        for (slot, range) in f.fresh.iter_mut().zip(ranges) {
            *slot = if range == largest { (range.0 + HEAP_BYTES, range.1) } else { range };
            f.free += ((slot.1 - slot.0) / PAGE as u64) as usize;
        }
        f.total = f.free;
    });
}

/// Add memory that the firmware was still using when we started.
/// # Safety
/// The ranges must be RAM that is mapped at its own address and no longer used.
pub(crate) unsafe fn reclaim(ranges: impl Iterator<Item = (u64, u64)>) {
    FRAMES.with(|f| {
        for (start, end) in ranges {
            // Join it to a neighbour if possible. If the list is full, go without.
            let slot = f.fresh.iter().position(|r| r.0 < r.1 && r.1 == start)
                .or_else(|| f.fresh.iter().position(|r| r.0 >= r.1));
            if let Some(i) = slot {
                let joined = f.fresh[i].0 < f.fresh[i].1;
                f.fresh[i] = (if joined { f.fresh[i].0 } else { start }, end);
                f.free += ((end - start) / PAGE as u64) as usize;
                f.total += ((end - start) / PAGE as u64) as usize;
            }
        }
    });
}

pub fn heap_free() -> usize {
    ALLOCATOR.0.with(|h| h.free_bytes())
}
struct Allocator(Global<Heap>);
// SAFETY: `Heap` meets the contract, and `Global` keeps calls apart.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.0.with(|h| h.allocate(layout))
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: the caller got it from `alloc`.
        self.0.with(|h| unsafe { h.free(at, layout) })
    }
}
#[global_allocator]
static ALLOCATOR: Allocator = Allocator(Global::new(Heap::new()));
