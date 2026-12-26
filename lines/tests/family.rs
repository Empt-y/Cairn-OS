//! The real exit order, lines, collection and turns. No hardware or app code.
//! The three observable boundaries below check the whole set, not just
//! the member being freed. Leave notices and Closed waits intact for inspection.
extern crate alloc;
#[path = "../../kernel/src/family.rs"]
mod family;
#[path = "../../kernel/src/turns.rs"]
#[allow(dead_code)]
mod turns;

use lines::*;
use std::collections::{BTreeMap, BTreeSet};
use turns::Turns;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Ending {
    Stopped,
    DeviceOutside,
    Exited(u32),
}
impl Ending {
    fn encode(self) -> Self {
        self
    }
}
fn one(ending: Ending) -> Ending {
    ending
}
#[derive(Debug, PartialEq)]
enum Error {
    NotFound,
}
type Answer = Result<Ending, Error>;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Ready,
    Ended(Ending),
    Waiting { slot: usize, child: usize },
}
struct Container {
    parent: Option<usize>,
    state: State,
    body: Option<()>,
    until: Option<u64>,
    answered: Option<usize>,
}
struct Kernel {
    containers: Vec<Option<Container>>,
    slots: Box<[[Thing; SLOTS]; PLACES]>,
    entries: Box<[[Entry; LINES]; PLACES]>,
    seats: [Seat; PLACES],
    turns: Turns,
    expected: BTreeSet<usize>,
    answers: Vec<(usize, Answer)>,
    settlements: usize,
}

impl Kernel {
    fn new() -> Self {
        Self {
            containers: (0..PLACES).map(|_| None).collect(),
            slots: vec![[Thing::Empty; SLOTS]; PLACES].try_into().unwrap(),
            entries: vec![[Entry::Free; LINES]; PLACES].try_into().unwrap(),
            seats: [Seat::EMPTY; PLACES],
            turns: Turns::new(),
            expected: BTreeSet::new(),
            answers: vec![],
            settlements: 0,
        }
    }
    fn lines(&mut self) -> Lines<'_> {
        Lines { seats: &mut self.seats, slots: &mut self.slots, entries: &mut self.entries }
    }
    fn state(&self, i: usize) -> Option<State> {
        self.containers[i].as_ref().map(|c| c.state)
    }
    fn start(&mut self, place: usize, parent: Option<usize>) -> Option<usize> {
        assert!(self.containers[place].is_none());
        self.containers[place] =
            Some(Container { parent, state: State::Ready, body: Some(()), until: Some(29), answered: None });
        self.lines().enter(place);
        parent.map(|p| self.lines().put(p, Thing::Child { place }).unwrap())
    }
    fn check_order(&self) {
        let gone = &self.expected;
        for &i in gone {
            assert!(!self.seats[i].open);
            assert_eq!(self.seats[i].wait, Wait::Nothing);
            assert!(self.slots[i].iter().all(|t| *t == Thing::Empty));
            assert!(self.entries[i].iter().all(|e| *e == Entry::Free));
            if let Some(c) = &self.containers[i] {
                assert!(matches!(c.state, State::Ended(_)));
                assert_eq!(c.until, None);
            }
        }
        for c in self.containers.iter().flatten() {
            assert!(!c.answered.is_some_and(|i| gone.contains(&i)));
        }
        for seat in self.seats {
            if let Wait::Asking { to, .. } | Wait::Asked { by: to } = seat.wait {
                assert!(!gone.contains(&to));
            }
        }
        for slot in self.slots.iter().flatten() {
            if let Thing::Line { to, .. } = slot {
                assert!(!gone.contains(to));
            }
        }
        assert!(!self.turns.current().is_some_and(|i| gone.contains(&i)));
    }
    fn free_place(&mut self, i: usize) {
        self.check_order();
        assert!(self.expected.contains(&i));
        assert!(self.containers[i].as_ref().unwrap().body.is_none());
        self.containers[i] = None;
    }
    fn answer(&mut self, i: usize, result: Answer) {
        self.check_order();
        assert!(!self.expected.contains(&i));
        self.containers[i].as_mut().unwrap().state = State::Ready;
        self.answers.push((i, result));
    }
    fn settle(&mut self) {
        self.check_order();
        self.settlements += 1;
    }
    fn finish(&mut self, root: usize, ending: Ending, expected: &[usize]) {
        self.expected = expected.iter().copied().collect();
        let old = self.settlements;
        self.end(root, ending);
        assert_eq!(self.settlements, old + 1);
        for &i in expected {
            if i != root {
                assert_eq!(self.state(i), None);
            }
        }
    }
    fn line(&mut self, maker: usize, who: usize, number: u64) -> usize {
        let mut l = self.lines();
        let slot = l.make_shared(maker, number).unwrap();
        let copy = l.put(who, l.thing(maker, slot)).unwrap();
        l.close(maker, slot);
        copy
    }
}

#[test]
fn answered_child_cannot_give_its_turn_to_a_replacement() {
    let mut k = Kernel::new();
    k.start(0, None);
    let child = k.start(1, Some(0)).unwrap();
    let slot = k.line(0, 1, 8);
    assert_eq!(k.turns.next(|i| (i == 1).then_some(i)), Some(1));
    k.lines().ask(1, slot, None, 1).unwrap();
    k.turns.give(1, 0);
    let old = k.lines().take(0, 1).unwrap();
    k.lines().answer(0, 1, old.serial, None).unwrap();
    k.containers[0].as_mut().unwrap().answered = Some(1);
    // STOP, WAIT and LAUNCH before the service calls RECEIVE.
    k.finish(1, Ending::Stopped, &[1]);
    assert_eq!(k.collect(0, child, 1), Ok(Ending::Stopped));
    k.start(1, Some(0));
    assert_eq!(k.containers[0].as_ref().unwrap().answered, None);
    k.turns.give_back(1);
    assert_eq!(k.turns.current(), Some(0));
}

#[test]
fn t03_old_line_and_late_answer_after_reuse() {
    let mut k = Kernel::new();
    k.start(0, None);
    let child = k.start(1, Some(0)).unwrap();
    k.start(2, Some(1));
    k.start(3, Some(0));
    let old_line = k.line(2, 3, 17);
    let slot = k.line(3, 2, 18);
    k.lines().ask(2, slot, None, 1).unwrap();
    let old = k.lines().take(3, 2).unwrap();
    k.finish(1, Ending::Exited(17), &[1, 2]);
    assert_eq!(k.state(1), Some(State::Ended(Ending::Exited(17))));
    assert!(k.containers[1].as_ref().unwrap().body.is_none());
    assert_eq!(k.lines().ask(0, child, None, 0), Err(Refusal::Closed));
    k.end(1, Ending::Stopped);
    assert_eq!(k.settlements, 1);
    assert_eq!(k.collect(0, child, 1), Ok(Ending::Exited(17)));
    k.start(1, Some(0));
    k.start(2, Some(1));
    k.lines().make_shared(2, 17).unwrap();
    assert_eq!(k.lines().ask(3, old_line, None, 2), Err(Refusal::Closed));
    let new_slot = k.line(3, 2, 18);
    k.lines().ask(2, new_slot, None, 3).unwrap();
    let new = k.lines().take(3, 2).unwrap();
    assert_ne!(old.serial, new.serial);
    assert_eq!(k.lines().answer(3, 2, old.serial, None), Err(Refusal::NotWaiting));
    assert_eq!(k.lines().answer(3, 2, new.serial, None), Ok(None));
}

#[test]
fn parent_and_child_end_during_a_question_or_answer_in_either_direction() {
    for (asker, service) in [(9, 1), (1, 9), (1, 4), (4, 1)] {
        for taken in [false, true] {
            let mut k = Kernel::new();
            k.start(0, None);
            let outer = k.start(9, Some(0)).unwrap();
            let child = k.start(1, Some(9)).unwrap();
            k.start(4, Some(0));
            k.containers[0].as_mut().unwrap().state = State::Waiting { child: 9, slot: outer };
            let slot = if asker == 9 { child } else { k.line(service, asker, 90) };
            assert_eq!(k.lines().ask(asker, slot, None, 1), Ok(service));
            if taken {
                k.lines().take(service, asker).unwrap();
            }
            k.finish(9, Ending::DeviceOutside, &[9, 1]);
            assert_eq!(k.answers, [(0, Ok(Ending::DeviceOutside))]);
            assert_eq!(k.state(9), None);
            assert_eq!(k.lines().thing(0, outer), Thing::Empty);
            assert_eq!(k.lines().wait(4), if asker == 4 { Wait::Closed } else { Wait::Nothing });
            assert_eq!(k.lines().answer(service, asker, 1, None), Err(Refusal::NotWaiting));
            if service == 4 {
                assert_eq!(k.lines().dropped(4), Some(90));
                assert_eq!(k.lines().dropped(4), None);
            }
        }
    }
}

#[test]
fn surviving_parent_asking_through_child_gets_closed_and_can_collect() {
    for taken in [false, true] {
        let mut k = Kernel::new();
        k.start(0, None);
        let slot = k.start(1, Some(0)).unwrap();
        assert_eq!(k.lines().ask(0, slot, None, 0), Ok(1));
        if taken {
            assert_eq!(k.lines().take(1, 0).unwrap().number, 0);
        }
        k.finish(1, Ending::Exited(7), &[1]);
        assert_eq!(k.lines().wait(0), Wait::Closed);
        assert_eq!(k.lines().thing(0, slot), Thing::Child { place: 1 });
        k.lines().stop_waiting(0); // settle delivers Closed
        assert_eq!(k.collect(0, slot, 1), Ok(Ending::Exited(7)));
        assert_eq!(k.lines().thing(0, slot), Thing::Empty);
        assert_eq!(k.state(1), None);
    }
}

#[test]
fn only_the_child_being_waited_for_can_wake_its_parent() {
    let mut k = Kernel::new();
    k.start(0, None);
    let one = k.start(1, Some(0)).unwrap();
    let two = k.start(2, Some(0)).unwrap();
    let waiting = State::Waiting { slot: two, child: 2 };
    k.containers[0].as_mut().unwrap().state = waiting;
    k.finish(1, Ending::Exited(10), &[1]);
    assert!(k.answers.is_empty());
    assert_eq!(k.state(0), Some(waiting));
    assert_eq!(k.state(1), Some(State::Ended(Ending::Exited(10))));
    assert_eq!(k.state(2), Some(State::Ready));
    assert_eq!(k.lines().thing(0, one), Thing::Child { place: 1 });
    assert_eq!(k.lines().thing(0, two), Thing::Child { place: 2 });
    k.finish(2, Ending::Exited(20), &[2]);
    assert_eq!(k.answers, [(0, Ok(Ending::Exited(20)))]);
    assert_eq!(k.lines().thing(0, two), Thing::Empty);
    k.expected = BTreeSet::from([1]);
    assert_eq!(k.collect(0, one, 1), Ok(Ending::Exited(10)));
}

#[test]
fn shared_line_with_and_without_a_surviving_copy() {
    for survivor in [false, true] {
        let mut k = Kernel::new();
        k.start(0, None);
        k.start(6, Some(0));
        k.start(7, Some(6));
        k.start(1, Some(0));
        let s = k.line(0, 6, 97);
        let copy = k.lines().thing(6, s);
        k.lines().put(7, copy).unwrap();
        if survivor {
            k.lines().put(1, copy).unwrap();
        }
        k.finish(6, Ending::Stopped, &[6, 7]);
        if survivor {
            assert_eq!(k.lines().dropped(0), None);
            assert_eq!(k.lines().ask(1, 0, None, 1), Ok(0));
            assert_eq!(k.lines().take(0, 1).unwrap().number, 97);
            k.lines().stop_waiting(1);
            k.lines().close(1, 0);
        }
        assert_eq!(k.lines().dropped(0), Some(97));
        assert_eq!(k.lines().dropped(0), None);
    }
}

#[test]
fn full_notice_table_needs_no_more_space() {
    let mut k = Kernel::new();
    k.start(0, None);
    k.start(1, Some(0));
    for n in 1..LINES {
        let s = k.lines().make_shared(0, n as u64).unwrap();
        k.lines().close(0, s);
    }
    k.line(0, 1, LINES as u64);
    assert_eq!(k.lines().make_shared(0, 1000), Err(Refusal::Full));
    k.finish(1, Ending::Stopped, &[1]);
    for n in 1..=LINES {
        assert_eq!(k.lines().dropped(0), Some(n as u64));
    }
    assert_eq!(k.lines().dropped(0), None);
}

#[test]
fn full_tables_preserve_existing_notices_and_every_number() {
    let mut k = Kernel::new();
    let mut gone = [false; PLACES];
    // Four holders per line. Fill the rest with earlier notices, including
    // entries beyond the last live line. Vary the maker and holder order.
    for p in 0..PLACES {
        k.lines().enter(p);
        gone[p] = p % 3 != 0;
        for e in 0..LINES {
            let number = (1 + p * LINES + e) as u64;
            k.entries[p][e] = if e < 16 { Entry::Held { number, scope: Scope::Shared } } else { Entry::Dropped { number, shared: true } };
        }
        for s in 0..SLOTS {
            k.slots[p][s] = Thing::Line { to: (p + s % 4) % PLACES, entry: s / 4 };
        }
    }
    k.lines().leave_set(&gone);
    for p in 0..PLACES {
        for e in 0..LINES {
            let number = (1 + p * LINES + e) as u64;
            // Each survivor still holds its own lines.
            let expected = if gone[p] {
                Entry::Free
            } else if e < 16 {
                Entry::Held { number, scope: Scope::Shared }
            } else {
                Entry::Dropped { number, shared: true }
            };
            assert_eq!(k.entries[p][e], expected);
        }
        for s in 0..SLOTS {
            let to = (p + s % 4) % PLACES;
            let expected = if gone[p] {
                Thing::Empty
            } else if gone[to] {
                Thing::Cut
            } else {
                Thing::Line { to, entry: s / 4 }
            };
            assert_eq!(k.slots[p][s], expected);
        }
    }
}

#[test]
fn pending_loan_cannot_reach_a_new_maker() {
    let mut k = Kernel::new();
    k.start(0, None);
    let child = k.start(1, Some(0)).unwrap();
    k.start(2, Some(0));
    k.start(3, Some(0));
    let gift = k.line(1, 2, 33);
    let service = k.line(3, 2, 34);
    k.lines().ask(2, service, Some(gift), 1).unwrap();
    k.finish(1, Ending::Stopped, &[1]);
    k.collect(0, child, 1).unwrap();
    k.start(1, Some(0));
    k.lines().make_shared(1, 33).unwrap();
    assert_eq!(k.lines().wait(2), Wait::Closed);
    assert_eq!(k.lines().next(3), None);
    assert_eq!(k.lines().take(3, 2), Err(Refusal::NotWaiting));
    assert_eq!(k.lines().thing(3, 0), Thing::Empty);
}

#[test]
fn sixteen_members_uncollected_child_and_all_places() {
    let mut k = Kernel::new();
    k.start(0, None);
    for p in 1..PLACES {
        // Four shell branches of at most sixteen, in descending place order.
        let parent = if p % 16 == 1 { 0 } else { p - 1 };
        k.start(PLACES - p, Some(if parent == 0 { 0 } else { PLACES - parent }));
    }
    k.finish(48, Ending::Exited(6), &[48]);
    assert_eq!(k.state(48), Some(State::Ended(Ending::Exited(6))));
    k.finish(63, Ending::Stopped, &(48..64).collect::<Vec<_>>());
    for i in 48..63 {
        k.start(i, Some(0));
    }
    k.finish(0, Ending::Exited(4), &(0..PLACES).collect::<Vec<_>>());
    assert!(k.containers.iter().all(Option::is_none));
    k.start(0, None);
    assert!(k.seats[0].open);
}

// A separate model builds a tree by recording ancestor lists at birth.
// Recompute the set of holders from the remaining grants, without using
// the kernel's parent walk, provisional notices or its decision to close.
#[test]
fn random_trees_copies_questions_and_reuse() {
    const SEED: u64 = 0xd8c1_57e5_2640_0031;
    let mut seed = SEED;
    let mut pick = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize % n
    };
    let mut retries = 0;
    for round in 0..256 {
        let mut k = Kernel::new();
        let mut ids: Vec<_> = (0..PLACES).collect();
        for i in 1..PLACES {
            ids.swap(i, pick(i + 1));
        }
        ids.truncate(8 + pick(PLACES - 7));
        let shell = ids[0];
        let root = ids[1 + pick(ids.len() - 1)];
        let mut path = vec![vec![]; PLACES];
        let mut rows = vec![vec![]; PLACES];
        let mut waits = [Wait::Nothing; PLACES];
        let mut serials = [0; PLACES];
        let mut saved = [None; PLACES];
        let mut names = BTreeMap::new();
        let mut replies = Vec::new();
        for (i, &p) in ids.iter().enumerate() {
            let parent = if i == 0 {
                None
            } else {
                let first = 1 + (i - 1) / 16 * 16;
                let parent = if first == i || pick(4) == 0 { shell } else { ids[first + pick(i - first)] };
                path[p] = path[parent].clone();
                rows[parent].push(Thing::Child { place: p });
                Some(parent)
            };
            path[p].push(p);
            k.start(p, parent);
        }
        for &maker in &ids {
            for entry in 0..1 + pick(3) {
                let number = 1 + pick(10000) as u64 * 4 + entry as u64;
                names.insert((maker, entry), number);
                let own = rows[maker].len();
                assert_eq!(k.lines().make_shared(maker, number), Ok(own));
                let line = Thing::Line { to: maker, entry };
                rows[maker].push(line);
                for _ in 0..pick(6) {
                    let who = ids[pick(ids.len())];
                    if rows[who].len() < SLOTS {
                        assert_eq!(k.lines().put(who, line), Some(rows[who].len()));
                        rows[who].push(line);
                    }
                }
            }
        }
        // Close some makers' copies only after filling rows, so the model
        // needs no free-slot allocator. Leave old notices pending too.
        for &p in &ids {
            for (slot, thing) in rows[p].iter_mut().enumerate() {
                if matches!(*thing, Thing::Line { to, .. } if to == p) && pick(3) != 0 {
                    k.lines().close(p, slot);
                    *thing = Thing::Empty;
                }
            }
            if pick(2) == 0 {
                saved[p] = Some(ids[pick(ids.len())]);
                k.containers[p].as_mut().unwrap().answered = saved[p];
            }
        }
        for &p in &ids {
            // Descending place numbers make a circle impossible.
            let choices: Vec<_> = rows[p]
                .iter()
                .enumerate()
                .filter_map(|(s, t)| match *t {
                    Thing::Line { to, entry } if to < p => Some((s, to, Some(entry))),
                    Thing::Child { place } if place < p => Some((s, place, None)),
                    _ => None,
                })
                .collect();
            if choices.is_empty() {
                continue;
            }
            let (slot, to, entry) = choices[pick(choices.len())];
            let order = if entry.is_none() { 0 } else { p as u64 + 1 };
            assert_eq!(k.lines().ask(p, slot, None, order), Ok(to));
            if pick(2) == 0 {
                waits[p] = Wait::Asking { to, entry, lend: None, order };
            } else {
                let t = k.lines().take(to, p).unwrap();
                assert_eq!(t.number, entry.map_or(0, |e| names[&(to, e)]));
                waits[p] = Wait::Asked { by: to };
                serials[p] = 1;
                replies.push((to, p, t.serial));
            }
        }

        let victims: Vec<_> = ids.iter().copied().filter(|&p| path[p].contains(&root)).collect();
        let gone = |p: usize| victims.contains(&p);
        k.finish(root, Ending::Exited(round), &victims);
        let mut held = BTreeSet::new();
        for p in 0..PLACES {
            assert_eq!(k.seats[p].open, ids.contains(&p) && !gone(p));
            assert_eq!(k.seats[p].asked, serials[p]);
            let wait = match waits[p] {
                _ if gone(p) => Wait::Nothing,
                Wait::Asking { to, .. } | Wait::Asked { by: to } if gone(to) => Wait::Closed,
                w => w,
            };
            assert_eq!(k.seats[p].wait, wait, "round {round}, place {p}");
            let answer = saved[p].filter(|&a| !gone(a) && !gone(p));
            assert_eq!(k.containers[p].as_ref().and_then(|c| c.answered), answer);
            for s in 0..SLOTS {
                let expected = match rows[p].get(s).copied() {
                    _ if gone(p) => Thing::Empty,
                    Some(Thing::Line { to, .. }) if gone(to) => Thing::Cut,
                    Some(line @ Thing::Line { to, entry }) => {
                        held.insert((to, entry));
                        line
                    }
                    Some(other) => other,
                    None => Thing::Empty,
                };
                assert_eq!(k.slots[p][s], expected, "round {round}, place {p}, slot {s}");
            }
        }
        for p in 0..PLACES {
            for e in 0..LINES {
                let expected = match names.get(&(p, e)) {
                    Some(&number) if held.contains(&(p, e)) => Entry::Held { number, scope: Scope::Shared },
                    Some(&number) if !gone(p) => Entry::Dropped { number, shared: true },
                    _ => Entry::Free,
                };
                assert_eq!(k.entries[p][e], expected, "round {round}, place {p}, entry {e}");
            }
        }

        let parent = path[root][path[root].len() - 2];
        let slot = rows[parent].iter().position(|t| *t == Thing::Child { place: root }).unwrap();
        k.lines().stop_waiting(parent);
        assert_eq!(k.collect(parent, slot, root), Ok(Ending::Exited(round)));
        // Recreate the same tree in the freed places with brand new lines.
        for &p in &victims {
            k.start(p, Some(path[p][path[p].len() - 2]));
        }
        for (to, p, old) in replies {
            if gone(p) {
                // Model the service issuing a fresh grant when ready.
                k.lines().stop_waiting(to);
                let grant = k.line(to, p, 1_000_000 + p as u64);
                k.lines().ask(p, grant, None, 1).unwrap();
                let fresh = k.lines().take(to, p).unwrap();
                assert_eq!(k.lines().answer(to, p, old, None), Err(Refusal::NotWaiting));
                assert_eq!(k.lines().answer(to, p, fresh.serial, None), Ok(None));
                retries += 1;
            } else if gone(to) {
                assert_eq!(k.lines().answer(to, p, old, None), Err(Refusal::NotWaiting));
            }
        }
    }
    assert!(retries > 100, "only {retries} late answers");
}
