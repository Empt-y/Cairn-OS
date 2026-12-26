//! Who runs next. Only this decides it, and it touches nothing else, so `lines/tests/turns.rs`
//! can check it without a kernel around it.
//!
//! A turn lasts until a tick. Quick requests don't end it. A question hands the rest of it to
//! the one asked, and the answer hands it back to whoever gave it, and to nobody else. After
//! it, the next family that has someone ready gets a turn: an app with all that it started
//! counts as one, so it gains nothing by starting more.
use alloc::vec::Vec;
use lines::PLACES;

pub struct Turns {
    /// Who goes on with the turn, if it isn't over.
    current: Option<usize>,
    /// Who gave the turn away with a question, the last one last.
    givers: Vec<usize>,
    /// The turn started somewhere between two ticks, so the first tick doesn't end it.
    /// Otherwise an app that stops just before each tick would leave the others next to nothing.
    late_start: bool,
    /// The family that had the last turn, and who had it in each.
    family: usize,
    last: [usize; PLACES],
}

impl Turns {
    pub fn new() -> Self {
        Turns { current: None, givers: Vec::with_capacity(PLACES), late_start: false, family: 0, last: [0; PLACES] }
    }
    /// `family` is None for whoever can't run now.
    pub fn next(&mut self, family: impl Fn(usize) -> Option<usize>) -> Option<usize> {
        if let Some(i) = self.current.filter(|&i| family(i).is_some()) {
            return Some(i);
        }
        self.end();
        let after = |last: usize, i: usize| (i + PLACES - last - 1) % PLACES;
        let (f, i) = (0..PLACES).filter_map(|i| family(i).map(|f| (f, i))).min_by_key(|&(f, i)| (after(self.family, f), after(self.last[f], i)))?;
        (self.family, self.last[f], self.current) = (f, i, Some(i));
        Some(i)
    }
    fn end(&mut self) {
        self.current = None;
        self.givers.clear();
    }
    pub fn tick(&mut self) {
        if !core::mem::take(&mut self.late_start) {
            self.end();
        }
    }
    /// The turn is over before a tick.
    pub fn stop(&mut self) {
        self.end();
        self.late_start = true;
    }
    /// Forget borrowed turns before places can be reused. The round-robin
    /// cursors (family and last) only say where the next search starts.
    pub fn forget(&mut self, gone: &[bool; PLACES]) {
        if self.current.is_some_and(|i| gone[i]) {
            self.stop();
        } else {
            self.givers.retain(|&i| !gone[i]);
        }
    }
    /// Nobody could run, up to this tick.
    pub fn idle(&mut self) {
        self.late_start = false;
    }
    pub fn give(&mut self, from: usize, to: usize) {
        self.givers.retain(|g| *g != from);
        self.givers.push(from);
        self.current = Some(to);
    }
    /// Whoever has the turn has answered this one. If it was their turn, they get it back.
    pub fn give_back(&mut self, to: usize) {
        if self.givers.last() == Some(&to) {
            self.givers.pop();
            self.current = Some(to);
        }
    }
    pub fn current(&self) -> Option<usize> {
        self.current
    }
}
