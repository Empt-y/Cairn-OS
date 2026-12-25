//! End one subtree in the kernel's single request loop. The host tests use
//! this same code with stand-ins for the body and the final kernel actions.
use super::{one, Answer, Ending, Error, Kernel, State, PLACES};

const _: () = assert!(PLACES <= u64::BITS as usize);

impl Kernel {
    /// One pass over the parents (including uncollected children), then at
    /// most PLACES visits. The shell's subtree can span several turn families.
    fn subtree(&self, root: usize) -> [bool; PLACES] {
        let mut children = [0u64; PLACES];
        for (i, c) in self.containers.iter().enumerate() {
            if let Some(parent) = c.as_ref().and_then(|c| c.parent) {
                children[parent] |= 1u64 << i;
            }
        }
        let mut gone = [false; PLACES];
        let mut pending = 1u64 << root;
        for _ in 0..PLACES {
            if pending == 0 {
                break;
            }
            let i = pending.trailing_zeros() as usize;
            pending &= pending - 1;
            gone[i] = true;
            pending |= children[i];
        }
        gone
    }

    pub(super) fn end(&mut self, root: usize, ending: Ending) {
        let Some(c) = &self.containers[root] else { return };
        if matches!(c.state, State::Ended(_)) {
            return;
        }
        let parent = c.parent;
        let gone = self.subtree(root);

        // No answer, delivery or reuse until every old reference is inert.
        self.lines().leave_set(&gone);
        self.turns.forget(&gone);
        for (i, c) in self.containers.iter_mut().enumerate() {
            let Some(c) = c else { continue };
            if gone[i] || c.answered.is_some_and(|asker| gone[asker]) {
                c.answered = None;
            }
            if gone[i] {
                c.state = State::Ended(if i == root { ending } else { Ending::Stopped });
                c.until = None;
            }
        }

        // Dropping the body drops Space. Space::drop (hal/src/space.rs)
        // drops Attached first: it disables the device and invalidates its
        // mappings (hal/src/iommu.rs) before Space frees any mapped frames.
        for (i, &leaving) in gone.iter().enumerate() {
            if leaving {
                if let Some(c) = &mut self.containers[i] {
                    c.body = None;
                }
                if i != root {
                    self.free_place(i);
                }
            }
        }
        // Only the root can have a surviving parent. Keep its name and
        // ending until WAIT, or collect now if the parent already waits.
        match parent {
            None => self.free_place(root),
            Some(p) => {
                if let Some(State::Waiting { slot, child }) = self.state(p) {
                    if child == root {
                        let result = self.collect(p, slot, root);
                        self.answer(p, result);
                    }
                }
            }
        }
        self.settle();
    }

    pub(super) fn collect(&mut self, parent: usize, slot: usize, child: usize) -> Answer {
        let Some(State::Ended(ending)) = self.state(child) else { return Err(Error::NotFound) };
        self.lines().close(parent, slot);
        self.free_place(child);
        Ok(one(ending.encode()))
    }
}
