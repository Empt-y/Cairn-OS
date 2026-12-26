//! Runs random steps, and checks the rules after each one against a much simpler model.
use lines::*;
use std::collections::{BTreeMap, BTreeSet};

struct World { seats: Box<[Seat; PLACES]>, slots: Box<[[Thing; SLOTS]; PLACES]>, entries: Box<[[Entry; LINES]; PLACES]> }
fn places<T: Clone + std::fmt::Debug>(one: T) -> Box<[T; PLACES]> {
    vec![one; PLACES].try_into().unwrap()
}
impl World {
    fn new() -> World {
        let mut w = World { seats: places(Seat::EMPTY), slots: places([Thing::Empty; SLOTS]), entries: places([Entry::Free; LINES]) };
        (0..6).for_each(|p| w.lines().enter(p));
        w
    }
    fn lines(&mut self) -> Lines<'_> {
        Lines { seats: &mut self.seats, slots: &mut self.slots, entries: &mut self.entries }
    }
}

#[test]
fn an_answer_reaches_its_asker_only() {
    let mut w = World::new();
    let mut l = w.lines();
    let slot = l.make_shared(0, 7).unwrap();
    for client in [1, 2] {
        assert_eq!(l.put(client, l.thing(0, slot)), Some(0));
        assert_eq!(l.ask(client, 0, None, client as u64), Ok(0));
    }
    assert_eq!(l.next(0), Some(1));
    assert_eq!(l.take(2, 1), Err(Refusal::NotWaiting)); // it was for another
    let taken = l.take(0, 1).unwrap();
    assert_eq!(taken, Taken { number: 7, serial: 1, lent: None });
    assert_eq!(l.answer(2, 1, 1, None), Err(Refusal::NotWaiting)); // it holds the same line
    assert_eq!(l.answer(0, 2, 1, None), Err(Refusal::NotWaiting)); // not taken yet
    assert_eq!(l.answer(0, 1, 2, None), Err(Refusal::NotWaiting));
    let screen = l.put(0, Thing::Screen);
    assert_eq!(l.answer(0, 1, 1, screen), Err(Refusal::NotAllowed)); // only lines travel
    assert_eq!(l.answer(0, 1, 1, None), Ok(None));
    assert_eq!(l.answer(0, 1, 1, None), Err(Refusal::NotWaiting)); // once is enough
    // The asker ends, another moves in and asks. The answer to the first can't reach it.
    let old = l.take(0, 2).unwrap().serial;
    l.leave(2);
    l.enter(2);
    let again = l.put(2, l.thing(0, slot)).unwrap();
    l.ask(2, again, None, 9).unwrap();
    l.take(0, 2).unwrap();
    assert_eq!(l.answer(0, 2, old, None), Err(Refusal::NotWaiting));
}

#[test]
fn a_cut_line_is_cut_for_all() {
    let mut w = World::new();
    let mut l = w.lines();
    let (a, b) = (l.make_shared(0, 1).unwrap(), l.make_shared(0, 2).unwrap());
    for client in 1..5 {
        l.put(client, l.thing(0, a));
        l.put(client, l.thing(0, b));
    }
    l.ask(1, 0, None, 1).unwrap();
    l.ask(2, 1, None, 2).unwrap();
    l.ask(3, 0, None, 3).unwrap();
    l.take(0, 3).unwrap();
    l.cut(0, 1).unwrap();
    assert_eq!(l.wait(1), Wait::Closed);
    assert_eq!(l.next(0), Some(2));
    assert_eq!(l.answer(0, 3, 1, None), Ok(None)); // taken before the cut
    for client in 1..5 {
        assert_eq!(l.thing(client, 0), Thing::Cut);
        assert!(matches!(l.thing(client, 1), Thing::Line { .. }));
    }
    l.stop_waiting(1);
    assert_eq!(l.ask(1, 0, None, 4), Err(Refusal::Closed));
}

#[test]
fn the_last_copy_is_noticed() {
    let mut w = World::new();
    let mut l = w.lines();
    let slot = l.make_shared(0, 5).unwrap();
    l.put(1, l.thing(0, slot));
    l.close(0, slot);
    assert_eq!(l.dropped(0), None);
    l.leave(1);
    assert_eq!(l.dropped(0), Some(5));
    assert_eq!(l.dropped(0), None);
    // A number that is made again before it was told of isn't dropped any more.
    let slot = l.make_shared(0, 5).unwrap();
    l.close(0, slot);
    l.make_shared(0, 5).unwrap();
    assert_eq!(l.dropped(0), None);
}

#[test]
fn nobody_waits_in_a_circle() {
    let mut w = World::new();
    let mut l = w.lines();
    let own: Vec<_> = (0..3).map(|p| l.make_shared(p, 1).unwrap()).collect();
    for p in 0..3 {
        l.put(p, l.thing((p + 1) % 3, own[(p + 1) % 3]));
    }
    assert_eq!(l.ask(0, 0, None, 1), Err(Refusal::Circle));
    assert_eq!(l.ask(0, 1, None, 1), Ok(1));
    assert_eq!(l.ask(1, 1, None, 2), Ok(2));
    assert_eq!(l.ask(2, 1, None, 3), Err(Refusal::Circle));
}

/// Checks the rules above after each of 400,000 random steps, and counts what the steps did, so
/// that a test which never gets a question through can't pass unnoticed.
#[test]
fn random_steps_keep_the_rules() {
    let mut seed = 1u64;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as usize % n
    };
    // Asked, taken with a line lent, answered with one, waiting for somebody who ended, a line to them cut.
    let mut done = [0; 5];
    for round in 0..1000 {
        let mut w = World::new();
        // Who may hold which line, by (service, number), as given by the steps themselves.
        let mut given: BTreeMap<(usize, u64), BTreeSet<usize>> = BTreeMap::new();
        for step in 0..400u64 {
            let (who, other, slot, number) = (random(6), random(6), random(5), random(4) as u64);
            let named = |w: &World, who: usize, slot: usize| match w.slots[who][slot] {
                Thing::Line { to, entry } => match w.entries[to][entry] {
                    Entry::Held { number, .. } => Some((to, number)),
                    e => panic!("a line to {e:?}"),
                },
                _ => None,
            };
            // Mostly aim at what is there: a line to somebody else, and somebody who waits for `who`.
            let lines: Vec<usize> = (0..SLOTS).filter(|s| matches!(w.slots[who][*s], Thing::Line { .. })).collect();
            let foreign: Vec<usize> = lines.iter().copied().filter(|s| !matches!(w.slots[who][*s], Thing::Line { to, .. } if to == who)).collect();
            let askers: Vec<usize> = (0..6).filter(|p| w.seats[*p].wait == Wait::Asked { by: who }).collect();
            let pick = |from: &[usize], n: usize, or: usize| if n % 4 == 0 || from.is_empty() { or } else { from[n % from.len()] };
            let (through, lend, asker) = (pick(&foreign, random(64), slot), pick(&lines, random(64), slot), pick(&askers, random(64), other));
            let holds_before = named(&w, who, slot);
            let (waits, slots) = (w.seats.iter().map(|s| s.wait).collect::<Vec<_>>(), w.slots.clone());
            let mut l = w.lines();
            // Whoever waits for an answer does nothing else. It can only end.
            let blocked = matches!(l.wait(who), Wait::Asking { .. } | Wait::Asked { .. });
            match if blocked { 9 } else { random(12) } {
                0 if l.make_shared(who, number).is_ok() => { given.entry((who, number)).or_default().insert(who); }
                // Seldom, or there would be hardly a line to ask through.
                1 if step % 4 == 0 && l.cut(who, number).is_ok() => { given.remove(&(who, number)); }
                2 => l.close(who, slot),
                3 | 4 if l.wait(who) == Wait::Nothing => {
                    done[0] += l.ask(who, through, (random(2) == 0).then_some(lend), step).is_ok() as u32;
                }
                // As the kernel does for a new app: it gets a copy of what its starter has.
                10 | 11 => if let Some(line) = holds_before {
                    if l.put(other, l.thing(who, slot)).is_some() { given.get_mut(&line).unwrap().insert(other); }
                },
                5 | 6 => if let Some(asker) = l.next(who) {
                    if let Wait::Asking { lend, .. } = l.wait(asker) {
                        let lent = lend.and_then(|s| named(&w, asker, s));
                        if let Ok(taken) = w.lines().take(who, asker) {
                            assert_eq!(taken.lent.is_some(), lent.is_some());
                            if let Some(line) = lent { done[1] += 1; given.get_mut(&line).unwrap().insert(who); }
                        }
                    }
                },
                7 | 8 => {
                    let serial = l.seats[asker].asked;
                    let owed = l.wait(asker) == Wait::Asked { by: who };
                    assert_eq!(l.answer(who, asker, serial.wrapping_sub(1), Some(lend)), Err(Refusal::NotWaiting));
                    let got = l.answer(who, asker, serial, (random(4) > 0).then_some(lend));
                    assert!(owed || got == Err(Refusal::NotWaiting));
                    if let Ok(Some(_)) = got { done[2] += 1; given.get_mut(&named(&w, who, lend).unwrap()).unwrap().insert(asker); }
                }
                9 if random(if blocked { 60 } else { 12 }) == 0 => {
                    let mut gone = [false; PLACES];
                    gone[who] = true;
                    if random(2) == 0 {
                        l.leave(who);
                    } else {
                        gone[other] = true;
                        gone[random(6)] = true;
                        l.leave_set(&gone);
                    }
                    for p in 0..6 {
                        if gone[p] {
                            assert!(!l.seats[p].open);
                            assert_eq!(l.wait(p), Wait::Nothing);
                            l.enter(p);
                            continue;
                        }
                        // For the others, only what led to those who ended has changed.
                        match waits[p] {
                            Wait::Asking { to, .. } | Wait::Asked { by: to } if gone[to] => { done[3] += 1; assert_eq!(l.wait(p), Wait::Closed); }
                            Wait::Asking { lend: Some(s), .. }
                                if matches!(slots[p][s], Thing::Line { to, .. } if gone[to]) => {
                                    assert_eq!(l.wait(p), Wait::Closed);
                                }
                            before => assert_eq!(l.wait(p), before),
                        }
                        for s in 0..SLOTS {
                            match slots[p][s] {
                                Thing::Line { to, .. } if gone[to] => { done[4] += 1; assert_eq!(l.thing(p, s), Thing::Cut); }
                                before => assert_eq!(l.thing(p, s), before),
                            }
                        }
                    }
                    given.retain(|line, _| !gone[line.0]);
                    given.values_mut().for_each(|holders| holders.retain(|p| !gone[*p]));
                }
                _ => { l.dropped(who); if l.wait(who) == Wait::Closed { l.stop_waiting(who) } }
            }
            // Nobody has a line that nobody gave, and each leads to a row that is in use.
            let mut held = BTreeSet::new();
            for p in 0..6 {
                for s in 0..SLOTS {
                    if let Some(line) = named(&w, p, s) {
                        assert!(given.get(&line).is_some_and(|h| h.contains(&p)), "round {round}, step {step}: {p} has {line:?}");
                        held.insert(line);
                    }
                }
                // Whoever waits, waits for someone who is there, and not for itself.
                let (mut at, mut steps) = (p, 0);
                while let Wait::Asking { to, .. } | Wait::Asked { by: to } = w.seats[at].wait {
                    assert!(w.seats[to].open && to != p, "round {round}, step {step}");
                    at = to;
                    steps += 1;
                    assert!(steps <= PLACES);
                }
            }
            for p in 0..6 {
                for e in w.entries[p] {
                    if let Entry::Held { number, .. } = e { assert!(held.contains(&(p, number)), "round {round}, step {step}: nobody has {p}'s {number}"); }
                }
            }
        }
    }
    assert!(done.iter().all(|n| *n > 500), "too little happened: {done:?}");
}
