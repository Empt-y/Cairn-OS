//! The rules of Cairn's memory allocator: which memory is given out, and what is free.
//!
//! Free blocks form a list sorted by address, and neighbours are merged when a block is freed.
//! The list is kept in the free memory itself: the first 16 bytes of a free block are its `Node`.
//! All sizes and addresses are multiples of 16 bytes.
//!
//! This crate never touches memory. It asks a `Memory` to, which `heap` has, and it is proved that it only
//! asks for memory that is free. Like `lines`, it is plainer than usual Rust, so that Rattle can prove
//! things about the same source.
#![cfg_attr(not(test), no_std)]

pub const UNIT: usize = 16;

/// What a free block starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    /// The length of the block.
    pub size: usize,
    /// Where the next free block is. 0 if this is the last one.
    pub next: usize,
}

/// Memory that nodes can be kept in. What is claimed here isn't proved: whoever implements it
/// has to see to it. `mine` stands for the addresses that it may be asked for.
pub trait Memory {
    //@ ghost holds: { Self → ℕ → types.Node };
    //@ ghost mine: { Self → ℕ → Type 0 };

    /// The node at this address.
    fn read(&self, at: usize) -> Node
        //@ requires { (at % 16 ≡ 0) × mine self.now at }
        //@ ensures { result ≡ holds self.now at }
    ;
    /// Put a node there.
    fn write(&mut self, at: usize, node: Node)
        //@ requires { (at % 16 ≡ 0) × mine self.old at }
        //@ ensures there { holds self.new at ≡ node }
        //@ ensures others { (other : ℕ) → other % 16 ≡ 0 → other ≢ at → holds self.new other ≡ holds self.old other }
        //@ ensures mine { (other : ℕ) → mine self.old other → mine self.new other }
    ;
}

pub struct Blocks {
    /// Where the first free block is. 0 if there is none.
    pub first: usize,
    /// How many bytes are free.
    pub free: usize,
}

/// The first multiple of `unit` from here on.
fn round_up(value: usize, unit: usize) -> Option<usize>
    //@ requires { 0 < unit }
    //@ ensures up { (up : ℕ) → result ≡ Some up → (value ≤ up) × (up % unit ≡ 0) × specs.Least value unit up }
    //@ ensures none { result ≡ None → (p : ℕ) → value ≤ p → p % unit ≡ 0 → 2 ^ 64 ≤ p }
{
    let over = value % unit;
    if over == 0 {
        return Some(value);
    }
    value.checked_add(unit - over)
}

/// How much memory is taken for a request of so many bytes.
fn rounded(bytes: usize) -> Option<usize>
    //@ ensures up { (size : ℕ) → result ≡ Some size → size ≡ specs.rounded bytes }
    //@ ensures none { result ≡ None → 2 ^ 64 ≤ specs.rounded bytes }
{
    let least = if bytes == 0 { 1 } else { bytes };
    round_up(least, UNIT)
}

/// The first place in a block for `size` bytes at a multiple of `step`.
fn place(start: usize, length: usize, size: usize, step: usize) -> Option<usize>
    //@ requires { (0 < step) × (start + length < 2 ^ 64) }
    //@ ensures found { (at : ℕ) → result ≡ Some at → (start ≤ at) × (at % step ≡ 0) × (at + size ≤ start + length) × specs.Least start step at }
    //@ ensures none { result ≡ None → (p : ℕ) → start ≤ p → p % step ≡ 0 → p + size ≤ start + length → ⊥ }
{
    let at = round_up(start, step)?;
    let end = at.checked_add(size)?;
    if end <= start + length { Some(at) } else { None }
}

impl Blocks {
    pub const fn new() -> Self
        //@ ensures { (result.first ≡ 0) × (result.free ≡ 0) }
    {
        Self { first: 0, free: 0 }
    }

    /// Take the first place that is good for `bytes` bytes, at a multiple of `align`.
    pub fn allocate<M: Memory>(&mut self, memory: &mut M, bytes: usize, align: usize) -> Option<usize>
        //@ ghost blocks: { List specs.Block }
        //@ requires { specs.Ready (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old blocks × specs.IsAlign align }
        //@ ensures { (after : List specs.Block) × specs.Ready (M-Memory.holds memory.new) (M-Memory.mine memory.new) self.new after × specs.Allocates blocks after bytes align result }
    {
        let size = rounded(bytes)?;
        let step = if align < UNIT { UNIT } else { align };
        let mut before = 0;
        let mut here = self.first;
        while here != 0 {
            let block = memory.read(here);
            if let Some(at) = place(here, block.size, size, step) {
                self.cut(memory, before, here, at, size);
                return Some(at);
            }
            before = here;
            here = block.next;
        }
        None
    }
    /// Take `size` bytes at `at` out of the block `here`. What is left on either side stays free.
    fn cut<M: Memory>(&mut self, memory: &mut M, before: usize, here: usize, at: usize, size: usize)
        //@ requires ready { (front : List specs.Block) × (block : specs.Block) × (back : List specs.Block) × specs.Cuts (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old front block back before here at size }
        //@ ensures { (front : List specs.Block) (block : specs.Block) (back : List specs.Block) → specs.Cuts (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old front block back before here at size → specs.Ready (M-Memory.holds memory.new) (M-Memory.mine memory.new) self.new (front ++ (specs.pieces block at size ++ back)) }
    {
        let block = memory.read(here);
        let (end, after) = (here + block.size, at + size);
        let mut next = block.next;
        if after < end {
            memory.write(after, Node { size: end - after, next });
            next = after;
        }
        if here < at {
            memory.write(here, Node { size: at - here, next });
            next = here;
        }
        self.link(memory, before, next);
        self.free -= size;
    }
    /// Let the block `before` lead to `next`, or the list itself if that is 0.
    fn link<M: Memory>(&mut self, memory: &mut M, before: usize, next: usize)
        //@ requires { (front : List specs.Block) × (old : ℕ) × specs.Links (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old.first front old before }
        //@ ensures front { (front : List specs.Block) (old : ℕ) → specs.Links (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old.first front old before → specs.Leads (M-Memory.holds memory.new) self.new.first front next }
        //@ ensures others { (other : ℕ) → other % 16 ≡ 0 → other ≢ before → M-Memory.holds memory.new other ≡ M-Memory.holds memory.old other }
        //@ ensures mine { (other : ℕ) → M-Memory.mine memory.old other → M-Memory.mine memory.new other }
        //@ ensures free { self.new.free ≡ self.old.free }
    {
        if before == 0 {
            self.first = next;
        } else {
            let node = memory.read(before);
            memory.write(before, Node { size: node.size, next });
        }
    }

    /// Give the list more memory: what there is between the first and the last multiple of 16.
    pub fn add<M: Memory>(&mut self, memory: &mut M, start: usize, size: usize)
        //@ ghost blocks: { List specs.Block }
        //@ requires ready { specs.Ready (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old blocks }
        //@ requires unused { specs.Unused (M-Memory.mine memory.old) blocks start size }
        //@ ensures { (after : List specs.Block) × specs.Ready (M-Memory.holds memory.new) (M-Memory.mine memory.new) self.new after × specs.Adds blocks after start size }
    {
        let Some(first) = round_up(start, UNIT) else { return };
        let skipped = first - start;
        if size < skipped {
            return;
        }
        let whole = (size - skipped) / UNIT * UNIT;
        if whole == 0 {
            return;
        }
        self.insert(memory, first, whole);
    }
    /// Take back what `allocate` gave for a request of `bytes` bytes.
    pub fn release<M: Memory>(&mut self, memory: &mut M, at: usize, bytes: usize)
        //@ ghost blocks: { List specs.Block }
        //@ requires ready { specs.Ready (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old blocks }
        //@ requires unused { specs.Unused (M-Memory.mine memory.old) blocks at (specs.rounded bytes) × (at % 16 ≡ 0) }
        //@ ensures { (after : List specs.Block) × specs.Ready (M-Memory.holds memory.new) (M-Memory.mine memory.new) self.new after × specs.Releases blocks after at (specs.rounded bytes) }
    {
        let Some(size) = rounded(bytes) else { return };
        self.insert(memory, at, size);
    }
    fn insert<M: Memory>(&mut self, memory: &mut M, start: usize, size: usize)
        //@ requires { (blocks : List specs.Block) × specs.Inserts (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old blocks start size }
        //@ ensures { (blocks : List specs.Block) → specs.Inserts (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old blocks start size → (after : List specs.Block) × specs.Ready (M-Memory.holds memory.new) (M-Memory.mine memory.new) self.new after × specs.Releases blocks after start size }
    {
        let mut before = 0;
        let mut after = self.first;
        while after != 0 && after < start {
            before = after;
            after = memory.read(after).next;
        }
        let node = join(memory, start, size, after);
        self.attach(memory, before, start, node);
        self.free += size;
    }
    /// Put a block with this node behind `before`, or make one of the two if they touch.
    fn attach<M: Memory>(&mut self, memory: &mut M, before: usize, start: usize, node: Node)
        //@ requires { (front : List specs.Block) × (rest : List specs.Block) × (old : ℕ) × specs.Attaches (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old.first front rest old before start node }
        //@ ensures blocks { (front : List specs.Block) (rest : List specs.Block) (old : ℕ) → specs.Attaches (M-Memory.holds memory.old) (M-Memory.mine memory.old) self.old.first front rest old before start node → (after : List specs.Block) × specs.Leads (M-Memory.holds memory.new) self.new.first after 0 × specs.Good 0 after × specs.Same after (front ++ (record { start = start; size = node.size } ∷ rest)) }
        //@ ensures mine { (other : ℕ) → M-Memory.mine memory.old other → M-Memory.mine memory.new other }
        //@ ensures free { self.new.free ≡ self.old.free }
    {
        if before != 0 {
            let other = memory.read(before);
            if before + other.size == start {
                memory.write(before, Node { size: other.size + node.size, next: node.next });
                return;
            }
        }
        memory.write(start, node);
        self.link(memory, before, start);
    }
}

/// The node for a new block. If it touches `after`, the one behind it, that becomes part of it.
fn join<M: Memory>(memory: &M, start: usize, size: usize, after: usize) -> Node
    //@ requires { (back : List specs.Block) × specs.Joins (M-Memory.holds memory.now) (M-Memory.mine memory.now) start size after back }
    //@ ensures { (back : List specs.Block) → specs.Joins (M-Memory.holds memory.now) (M-Memory.mine memory.now) start size after back → (rest : List specs.Block) × specs.Leads (M-Memory.holds memory.now) result.next rest 0 × specs.IsBlock start result.size × specs.Good (start + result.size) rest × specs.Same (record { start = start; size = result.size } ∷ rest) (record { start = start; size = size } ∷ back) }
{
    if after != 0 && start + size == after {
        let other = memory.read(after);
        return Node { size: size + other.size, next: other.next };
    }
    Node { size, next: after }
}
