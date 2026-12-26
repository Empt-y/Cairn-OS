//! Section 3 scenarios for the independent model and the actual tables.
//! The random test compares their results after each operation.
#[path = "lifetime/model.rs"]
mod model;
use lines::*;
use model::Life;
use model::{Lifetime::*, Model};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn t02_idle_parent_failed_start_and_private_grants() {
    let mut m = Model::default();
    let parent = m.birth(None);
    let desk = m.birth(Some(parent));
    let client = m.birth(Some(parent));
    let other = m.birth(Some(parent));
    m.issue((desk, 1), Pending(parent, client), parent);
    assert!(!m.hand((desk, 1), parent, other));
    assert!(m.hand((desk, 1), parent, client));
    assert_eq!(m.grants[&(desk, 1)].holders.len(), 1);
    m.issue((parent, 2), For(client), client);
    m.issue((parent, 3), Maker, parent);
    assert!(m.hand((parent, 3), parent, client));
    m.issue((desk, 4), Pending(parent, other), parent);
    m.end(other);
    assert!(m.notices.remove(&(desk, 4)));
    m.end(client);
    assert!(m.notices.remove(&(desk, 1)));
    assert!(m.notices.remove(&(parent, 2)));
    assert!(m.notices.is_empty());
    assert_eq!(m.grants[&(parent, 3)].holders.len(), 1);
}

#[test]
fn t03_ended_client_and_its_replacement_are_different() {
    let mut m = Model::default();
    let parent = m.birth(None);
    let desk = m.birth(Some(parent));
    let old = m.birth(Some(parent));
    m.issue((desk, 1), For(old), old);
    m.accept(old, (desk, 1));
    m.end(old);
    let new = m.birth(Some(parent));
    m.issue((desk, 2), For(new), new);
    m.accept(new, (desk, 2));
    assert!(!m.finish(old, desk, Some(3)));
    assert!(!m.finish(old, desk, None));
    assert!(m.finish(new, desk, Some(3)));
    assert_eq!(m.grants[&(desk, 3)].lifetime, For(new));
}

#[test]
fn t20_two_clients_one_helper_both_exit_orders() {
    for reverse in [false, true] {
        let mut m = Model::default();
        let parent = m.birth(None);
        let desk = m.birth(Some(parent));
        let a = m.birth(Some(parent));
        let b = m.birth(Some(parent));
        let helper = m.birth(Some(a));
        m.issue((desk, 1), For(a), a);
        m.issue((desk, 2), For(b), b);
        assert!(m.hand((desk, 1), a, helper));
        assert_eq!(m.grants[&(desk, 1)].lifetime, For(a));
        let order = if reverse { [(b, 2), (a, 1)] } else { [(a, 1), (b, 2)] };
        for (client, n) in order {
            m.end(client);
            assert!(m.notices.remove(&(desk, n)));
            assert!(m.notices.is_empty());
        }
    }
}

#[test]
fn t21_accepted_work_survives_without_authority_to_grant() {
    let mut m = Model::default();
    let shell = m.birth(None);
    let desk = m.birth(Some(shell));
    let client = m.birth(Some(shell));
    m.issue((desk, 1), Pending(shell, client), shell);
    m.accept(shell, (desk, 1));
    m.end(client);
    assert!(!m.finish(shell, desk, Some(2)));
    assert!(m.finish(shell, desk, None));
    assert!(!m.finish(shell, desk, None));
    assert!(m.grants.is_empty());
}

struct Tables {
    slots: Box<[[Thing; SLOTS]; PLACES]>,
    entries: Box<[[Entry; LINES]; PLACES]>,
    seats: [Seat; PLACES],
}
impl Tables {
    fn new() -> Self {
        Self {
            slots: vec![[Thing::Empty; SLOTS]; PLACES].try_into().unwrap(),
            entries: vec![[Entry::Free; LINES]; PLACES].try_into().unwrap(),
            seats: [Seat::EMPTY; PLACES],
        }
    }
    fn lines(&mut self) -> Lines<'_> {
        Lines { slots: &mut self.slots, seats: &mut self.seats, entries: &mut self.entries }
    }
}

fn launch(l: &mut Lines, parent: usize, p: usize) -> (Id, usize) {
    let id = l.reserve(parent, p).unwrap();
    (id, l.start(parent, id).unwrap())
}

fn setup(l: &mut Lines) -> usize {
    l.enter(0);
    launch(l, 0, 1).1 // shell's direct Child for desk
}

fn select(l: &mut Lines, desk: usize, id: Id, n: u64) -> usize {
    l.ask_for(0, desk, id, 0).unwrap();
    let token = l.take(1, 0).unwrap();
    let src = l.make(1, n).unwrap();
    let out = l.answer(1, 0, token.serial, Some(src)).unwrap().unwrap();
    assert_eq!(l.thing(1, src), Thing::Empty);
    assert_eq!(l.scope(0, out), Ok(Scope::Pending(id)));
    out
}

#[test]
fn t02_pending_siblings_reselection_and_idle_parent() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    let desk = setup(&mut l);
    let a = l.reserve(0, 2).unwrap();
    let b = l.reserve(0, 3).unwrap();
    let x = select(&mut l, desk, a, 11);
    let y = select(&mut l, desk, b, 22);
    assert_eq!(l.hand(0, x, a), Err(Refusal::NotAllowed)); // still reserved
    let child = l.start(0, a).unwrap();
    l.start(0, b).unwrap();
    assert_eq!(l.hand(0, x, b), Err(Refusal::NotAllowed));
    assert_eq!(l.hand(0, y, a), Err(Refusal::NotAllowed));
    assert_eq!(l.put(3, l.thing(0, x)), None);
    assert_eq!(l.ask(0, desk, Some(x), 1), Err(Refusal::NotAllowed));
    let file = l.hand(0, x, a).unwrap();
    assert_eq!(l.scope(2, file), Ok(Scope::For(a)));
    assert_eq!(l.thing(0, x), Thing::Empty);
    let private = l.make(0, 23).unwrap();
    let request = l.hand(0, private, a).unwrap();
    assert_eq!(l.scope(2, request), Ok(Scope::For(a)));
    let shared = l.make_shared(0, 24).unwrap();
    l.hand(0, shared, a).unwrap();
    l.ask(2, request, None, 1).unwrap();
    let q = l.take(0, 2).unwrap();
    let z = select(&mut l, desk, a, 33);
    assert_eq!(l.answer(0, 2, q.serial, Some(y)), Err(Refusal::NotAllowed));
    assert_eq!(l.scope(0, y), Ok(Scope::Pending(b)));
    let later = l.answer(0, 2, q.serial, Some(z)).unwrap().unwrap();
    assert_eq!(l.scope(2, later), Ok(Scope::For(a)));
    assert_eq!(l.thing(0, z), Thing::Empty);
    l.leave(2);
    assert_eq!(l.thing(0, child), Thing::Child { place: 2 });
    assert_eq!(l.scope(0, shared), Ok(Scope::Shared));
    assert_eq!(l.scope(0, y), Ok(Scope::Pending(b)));
    assert_eq!(l.dropped(0), Some(23));
    assert_eq!(l.dropped(0), None);
    assert_eq!(l.dropped(1), Some(11));
    assert_eq!(l.dropped(1), Some(33));
    assert_eq!(l.dropped(1), None);
}

#[test]
fn reservations_end_with_owner_and_explicit_cancellation() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    let desk = setup(&mut l);
    let target = l.reserve(0, 7).unwrap();
    select(&mut l, desk, target, 7);
    assert_eq!(l.cancel(1, target), Err(Refusal::NotAllowed));
    l.cancel(0, target).unwrap();
    assert_eq!(l.dropped(1), Some(7));
    assert_eq!(l.dropped(1), None);
    let next = l.reserve(0, 7).unwrap();
    assert_ne!(target, next);
    assert_eq!(l.start(0, target), Err(Refusal::NotAllowed));
    l.leave(0);
    assert_eq!(l.identity(7), None);
    l.enter(0);
    assert_ne!(l.reserve(0, 7).unwrap(), next);
}

#[test]
fn reparenting_is_refused() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    setup(&mut l);
    let (client, _) = launch(&mut l, 0, 2);
    assert_eq!(l.put(1, Thing::Child { place: 2 }), None);
    assert_eq!(l.put(0, Thing::Child { place: 2 }), None);
    let private = l.make(1, 4).unwrap();
    assert_eq!(l.hand(1, private, client), Err(Refusal::NotAllowed));
    assert_eq!(l.scope(1, private), Ok(Scope::Fresh));
}

#[test]
fn uncollected_child_prevents_place_reuse() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    setup(&mut l);
    let (id, slot) = launch(&mut l, 0, 2);
    l.leave(2);
    assert_eq!(l.reserve(0, 2), Err(Refusal::Full));
    l.enter(2);
    assert_eq!(l.identity(2), None);
    assert_eq!(l.ask(0, slot, None, 0), Err(Refusal::Closed));
    l.close(0, slot);
    assert_ne!(l.reserve(0, 2).unwrap(), id);
}

#[test]
fn t03_target_started_ended_and_reused_during_selection() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    let desk = setup(&mut l);
    let target = l.reserve(0, 2).unwrap();
    l.ask_for(0, desk, target, 0).unwrap();
    let old = l.take(1, 0).unwrap();
    let child = l.start(0, target).unwrap();
    l.leave(2);
    l.close(0, child);
    let (next, _) = launch(&mut l, 0, 2);
    assert_ne!(next, target);
    let stale = l.make(0, 91).unwrap();
    assert_eq!(l.hand(0, stale, target), Err(Refusal::Closed));
    assert_eq!(l.scope(0, stale), Ok(Scope::Fresh));
    assert_eq!(l.thing(2, 0), Thing::Empty);
    let gift = l.make(1, 45).unwrap();
    assert_eq!(l.answer(1, 0, old.serial, Some(gift)), Err(Refusal::Closed));
    assert_eq!(l.scope(1, gift), Ok(Scope::Fresh));
    assert_eq!(l.answer(1, 0, old.serial, None), Ok(None));
    l.ask_for(0, desk, next, 0).unwrap();
    let fresh = l.take(1, 0).unwrap();
    assert_eq!(l.answer(1, 0, old.serial, Some(gift)), Err(Refusal::NotWaiting));
    let s = l.answer(1, 0, fresh.serial, Some(gift)).unwrap().unwrap();
    assert_eq!(l.scope(0, s), Ok(Scope::Pending(next)));
}

#[test]
fn t20_helper_grant_keeps_the_original_client_in_both_orders() {
    for first in [2, 3] {
        let mut tables = Tables::new();
        let mut l = tables.lines();
        let desk = setup(&mut l);
        let (a, _) = launch(&mut l, 0, 2);
        let (b, _) = launch(&mut l, 0, 3);
        let (helper, _) = launch(&mut l, 2, 4);
        let x = select(&mut l, desk, a, 12);
        let y = select(&mut l, desk, b, 13);
        let ax = l.hand(0, x, a).unwrap();
        let by = l.hand(0, y, b).unwrap();
        let borrowed = l.hand(2, ax, helper).unwrap();
        assert_eq!(l.scope(4, borrowed), Ok(Scope::For(a)));
        l.leave(first);
        assert_eq!(l.dropped(1), Some(10 + first as u64));
        assert_eq!(l.dropped(1), None);
        if first == 2 {
            assert_eq!(l.scope(3, by), Ok(Scope::For(b)));
            assert_eq!(l.identity(4), None);
        } else {
            assert_eq!(l.scope(2, ax), Ok(Scope::For(a)));
            assert_eq!(l.scope(4, borrowed), Ok(Scope::For(a)));
            l.leave(4);
            assert_eq!(l.dropped(1), None);
        }
        l.leave(5 - first);
        assert_eq!(l.dropped(1), Some(15 - first as u64));
        assert_eq!(l.dropped(1), None);
    }
}

#[test]
fn t21_accepted_finish_can_complete_but_cannot_export_authority() {
    for taken in [false, true] {
        let mut tables = Tables::new();
        let mut l = tables.lines();
        let desk = setup(&mut l);
        let (a, _) = launch(&mut l, 0, 2);
        launch(&mut l, 0, 3);
        let x = select(&mut l, desk, a, 12);
        let file = l.hand(0, x, a).unwrap();
        let service = l.make_shared(3, 81).unwrap();
        let copy = l.put(2, l.thing(3, service)).unwrap();
        l.ask(2, copy, Some(file), 1).unwrap();
        let loan = l.take(3, 2).unwrap();
        let borrowed = loan.lent.unwrap();
        l.answer(3, 2, loan.serial, None).unwrap();
        assert_eq!(l.scope(3, borrowed), Ok(Scope::For(a)));
        l.ask(3, borrowed, None, 2).unwrap();
        let q = if taken { Some(l.take(1, 3).unwrap()) } else { None };
        l.leave(2);
        assert_eq!(l.thing(3, borrowed), Thing::Cut);
        assert_eq!(l.dropped(1), Some(12));
        assert_eq!(l.dropped(1), None);
        if let Some(q) = q {
            let fresh = l.make(1, 92).unwrap();
            let shared = l.make_shared(1, 93).unwrap();
            for gift in [shared, fresh] {
                assert_eq!(l.answer(1, 3, q.serial, Some(gift)), Err(Refusal::Closed));
            }
            assert_eq!(l.answer(1, 3, q.serial, None), Ok(None));
            assert_eq!(l.answer(1, 3, q.serial, None), Err(Refusal::NotWaiting));
        } else {
            assert_eq!(l.wait(3), Wait::Closed);
            assert_eq!(l.next(1), None);
        }
    }
}

#[test]
fn reservations_charge_family_and_place_capacity() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    setup(&mut l);
    for i in 2..=16 {
        l.reserve(1, i).unwrap();
        assert_eq!(l.reserve(0, i), Err(Refusal::Full));
    }
    assert_eq!(l.reserve(1, 17), Err(Refusal::Full));
    let old = l.identity(5).unwrap();
    l.cancel(1, old).unwrap();
    l.reserve(1, 17).unwrap();
    for i in 0..PLACES {
        if l.identity(i).is_none() {
            l.reserve(0, i).unwrap();
        }
        assert_eq!(l.reserve(0, i), Err(Refusal::Full));
    }
    assert_eq!(l.reserve(0, PLACES), Err(Refusal::Full));
}

#[test]
fn fresh_exports_and_private_notices_are_never_implicitly_shared() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    let desk = setup(&mut l);
    let shared = l.make_shared(1, 9).unwrap();
    let copy = l.put(0, l.thing(1, shared)).unwrap();
    let fresh = l.make(1, 10).unwrap();
    assert_eq!(l.make_shared(1, 10), Err(Refusal::NotAllowed));
    assert_eq!(l.put(0, l.thing(1, fresh)), None);
    let ours = l.make(0, 11).unwrap();
    assert_eq!(l.ask(0, copy, Some(ours), 1), Err(Refusal::NotAllowed));
    for slot in [copy, desk] {
        l.ask(0, slot, None, 1).unwrap();
        let q = l.take(1, 0).unwrap();
        assert_eq!(l.answer(1, 0, q.serial, Some(fresh)), Err(Refusal::NotAllowed));
        assert_eq!(l.scope(1, fresh), Ok(Scope::Fresh));
        l.answer(1, 0, q.serial, None).unwrap();
    }
    l.close(1, fresh);
    assert_eq!(l.make(1, 10), Err(Refusal::NotAllowed));
    assert_eq!(l.make_shared(1, 10), Err(Refusal::NotAllowed));
    assert_eq!(l.cut(1, 10), Err(Refusal::NotAllowed));
    assert_eq!(l.dropped(1), Some(10));
    assert_eq!(l.dropped(1), None);
    l.make(1, 10).unwrap();
    l.close(1, shared);
    l.close(0, copy);
    assert_eq!(l.make(1, 9), Err(Refusal::NotAllowed));
    l.make_shared(1, 9).unwrap();
    assert_eq!(l.dropped(1), None);
}

#[test]
fn full_destinations_move_nothing() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    let desk = setup(&mut l);
    let (client, _) = launch(&mut l, 0, 2);
    l.ask_for(0, desk, client, 0).unwrap();
    let token = l.take(1, 0).unwrap();
    let gift = l.make(1, 17).unwrap();
    while l.put(0, Thing::Clock).is_some() {}
    assert_eq!(l.answer(1, 0, token.serial, Some(gift)), Err(Refusal::Full));
    assert_eq!(l.scope(1, gift), Ok(Scope::Fresh));
    assert!(l.is_waiting(1, 0, token.serial));
    l.close(0, SLOTS - 1);
    let pending = l.answer(1, 0, token.serial, Some(gift)).unwrap().unwrap();
    while l.put(2, Thing::Clock).is_some() {}
    assert_eq!(l.hand(0, pending, client), Err(Refusal::Full));
    assert_eq!(l.scope(0, pending), Ok(Scope::Pending(client)));
    assert_eq!(l.dropped(1), None);
    l.close(2, 0);
    assert_eq!(l.hand(0, pending, client), Ok(0));
    assert_eq!(l.thing(0, pending), Thing::Empty);
    assert_eq!(l.scope(2, 0), Ok(Scope::For(client)));
}

#[test]
fn launch_with_pending_grant_is_atomic() {
    let mut t = Tables::new();
    let mut l = t.lines();
    let desk = setup(&mut l);
    let target = l.reserve(0, 2).unwrap();
    let other = l.reserve(0, 3).unwrap();
    let gift = select(&mut l, desk, target, 82);
    assert_eq!(l.start_with(0, other, gift), Err(Refusal::NotAllowed));
    assert!(!l.seats[3].open);
    assert_eq!(l.scope(0, gift), Ok(Scope::Pending(target)));
    while l.put(0, Thing::Clock).is_some() {}
    assert_eq!(l.start_with(0, target, gift), Err(Refusal::Full));
    assert!(!l.seats[2].open);
    assert_eq!(l.scope(0, gift), Ok(Scope::Pending(target)));
    l.close(0, SLOTS - 1);
    let (child, grant) = l.start_with(0, target, gift).unwrap();
    assert_eq!(l.thing(0, child), Thing::Child { place: 2 });
    assert_eq!(l.thing(0, gift), Thing::Empty);
    assert_eq!(l.scope(2, grant), Ok(Scope::For(target)));
    assert_eq!(l.dropped(1), None);
    l.leave(2);
    assert_eq!(l.make_shared(1, 82), Err(Refusal::NotAllowed));
    assert_eq!(l.dropped(1), Some(82));
    assert_eq!(l.dropped(1), None);
}

#[test]
fn pending_selection_can_ask_again_and_a_failed_start_releases_both() {
    let mut t = Tables::new();
    let mut l = t.lines();
    let desk = setup(&mut l);
    let target = l.reserve(0, 2).unwrap();
    let selection = select(&mut l, desk, target, 70);
    l.ask(0, selection, None, 1).unwrap();
    let q = l.take(1, 0).unwrap();
    let gift = l.make(1, 71).unwrap();
    let result = l.answer(1, 0, q.serial, Some(gift)).unwrap().unwrap();
    assert_eq!(l.scope(0, result), Ok(Scope::Pending(target)));
    l.cancel(0, target).unwrap();
    assert_eq!(l.thing(0, result), Thing::Cut);
    assert_eq!(l.thing(0, selection), Thing::Cut);
    assert_eq!(l.dropped(1), Some(70));
    assert_eq!(l.dropped(1), Some(71));
    assert_eq!(l.dropped(1), None);
}

#[test]
fn fixed_table_sizes() {
    let (thing, entry, seat) = (size_of::<Thing>(), size_of::<Entry>(), size_of::<Seat>());
    let total = PLACES * (SLOTS * thing + LINES * entry + seat);
    eprintln!("slot {thing} entry {entry} seat {seat} all tables {total}");
    assert!(thing <= 24 && entry <= 32 && seat <= 112);
}

// Separate birth numbers, lifetime predicates and holder sets in model.rs.
// Compare after every action, including refusals and collection of notices.
fn compare(l: &Lines, m: &Model, ids: &[(Id, Life)], step: usize) {
    let birth = |id: Id| ids.iter().find(|pair| pair.0 == id).unwrap().1;
    let mut seen = BTreeMap::<_, BTreeSet<_>>::new();
    let mut notices = BTreeSet::new();
    let mut live = BTreeSet::new();
    for p in 0..8 {
        let Some(id) = l.identity(p) else {
            assert!(l.slots[p].iter().all(|s| *s == Thing::Empty));
            assert!(l.entries[p].iter().all(|e| *e == Entry::Free));
            continue;
        };
        let who = birth(id);
        live.insert(who);
        for &slot in &l.slots[p] {
            if let Thing::Line { to, entry } = slot {
                let Entry::Held { number, scope } = l.entries[to][entry] else { panic!("dangling line") };
                let key = (birth(l.identity(to).unwrap()), number);
                let expected = &m.grants[&key];
                let state = match scope {
                    Scope::Shared => Maker,
                    Scope::For(target) => For(birth(target)),
                    Scope::Pending(target) => Pending(who, birth(target)),
                    Scope::Fresh => panic!("uncommitted grant at {step}"),
                };
                assert_eq!(state, expected.lifetime, "step {step}");
                assert!(seen.entry(key).or_default().insert(who), "duplicate copy at {step}");
            }
        }
        for &entry in &l.entries[p] {
            match entry {
                Entry::Dropped { number, .. } => assert!(notices.insert((who, number))),
                Entry::Held { number, .. } => assert!(m.grants.contains_key(&(who, number))),
                Entry::Marked { .. } => panic!("unfinished exit at {step}"),
                Entry::Free => {}
            }
        }
        match l.wait(p) {
            Wait::Asked { by } => assert_eq!(birth(l.identity(by).unwrap()), m.replies[&who].service),
            Wait::Nothing => assert!(!m.replies.contains_key(&who)),
            other => panic!("unexpected wait {other:?}"),
        }
    }
    assert_eq!(live, m.parents.keys().copied().collect());
    assert_eq!(notices, m.notices, "step {step}");
    assert_eq!(seen.len(), m.grants.len());
    for (key, g) in &m.grants {
        assert_eq!(seen[key], g.holders, "step {step}");
    }
}

#[test]
fn random_grants_against_birth_order_model() {
    const SEED: u64 = 0x30_02_03_20_21;
    let mut rng = SEED;
    let mut pick = |n: usize| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng >> 17) as usize % n
    };
    let mut steps = [0; 8];
    for _ in 0..128 {
        let mut tables = Tables::new();
        let mut l = tables.lines();
        let desk = setup(&mut l);
        let mut m = Model::default();
        let shell = m.birth(None);
        let service = m.birth(Some(shell));
        let mut ids = vec![(l.identity(0).unwrap(), shell), (l.identity(1).unwrap(), service)];
        let mut handles = [None; 8];
        let mut tokens = [None; 8];
        let mut serial = 10;
        for step in 0..96 {
            let p = 2 + pick(3);
            let helper = p + 3;
            let grant = |l: &Lines, holder: usize| {
                l.slots[holder]
                    .iter()
                    .enumerate()
                    .filter_map(|(s, t)| {
                        let Thing::Line { to: 1, entry } = *t else { return None };
                        let Entry::Held { number, scope } = l.entries[1][entry] else { panic!() };
                        Some((s, number, scope))
                    })
                    .collect::<Vec<_>>()
            };
            if let Some(id) = l.identity(p) {
                let who = ids.iter().find(|pair| pair.0 == id).unwrap().1;
                let action = pick(8);
                let pending = grant(&l, 0).into_iter().find(|&(_, _, s)| s == Scope::Pending(id));
                let files = grant(&l, p);
                match action {
                    0 | 1 => {
                        m.end(who);
                        if let Some(s) = handles[p].take() {
                            l.leave(p);
                            l.close(0, s);
                        } else {
                            l.cancel(0, id).unwrap();
                        }
                        for q in [p, helper] {
                            if let Some(old) = tokens[q].take() {
                                assert_eq!(l.answer(1, q, old, None), Err(Refusal::NotWaiting));
                            }
                        }
                        steps[0] += 1;
                    }
                    _ if handles[p].is_none() => {
                        handles[p] = Some(l.start(0, id).unwrap());
                        steps[1] += 1;
                    }
                    2 if pending.is_some() => {
                        let (slot, n, _) = pending.unwrap();
                        assert!(m.hand((service, n), shell, who));
                        l.hand(0, slot, id).unwrap();
                        steps[2] += 1;
                    }
                    3 if !files.is_empty() && tokens[p].is_none() => {
                        let (s, n, _) = files[pick(files.len())];
                        m.accept(who, (service, n));
                        l.ask(p, s, None, 1).unwrap();
                        tokens[p] = Some(l.take(1, p).unwrap().serial);
                        steps[3] += 1;
                    }
                    4 if tokens[p].is_some() => {
                        serial += 1;
                        assert!(m.finish(who, service, Some(serial)));
                        let gift = l.make(1, serial).unwrap();
                        l.answer(1, p, tokens[p].take().unwrap(), Some(gift)).unwrap();
                        steps[4] += 1;
                    }
                    5 if !files.is_empty() && tokens[p].is_none() => {
                        if let Some(h) = l.identity(helper) {
                            let h = ids.iter().find(|pair| pair.0 == h).unwrap().1;
                            m.end(h);
                            l.leave(helper);
                            l.close(p, handles[helper].take().unwrap());
                        } else {
                            let (id, slot) = launch(&mut l, p, helper);
                            let h = m.birth(Some(who));
                            ids.push((id, h));
                            handles[helper] = Some(slot);
                            let (s, n, _) = files[pick(files.len())];
                            assert!(m.hand((service, n), who, h));
                            l.hand(p, s, id).unwrap();
                        }
                        steps[5] += 1;
                    }
                    6 if pending.is_some() => {
                        if let Some(wrong) = l.identity(2 + (p - 1) % 3) {
                            let (s, n, _) = pending.unwrap();
                            let sibling = ids.iter().find(|pair| pair.0 == wrong).unwrap().1;
                            assert!(!m.hand((service, n), shell, sibling));
                            assert_eq!(l.hand(0, s, wrong), Err(Refusal::NotAllowed));
                            steps[6] += 1;
                        }
                    }
                    _ => {
                        serial += 1;
                        select(&mut l, desk, id, serial);
                        m.issue((service, serial), Pending(shell, who), shell);
                        steps[7] += 1;
                    }
                }
            } else {
                let id = l.reserve(0, p).unwrap();
                let who = m.birth(Some(shell));
                ids.push((id, who));
                serial += 1;
                select(&mut l, desk, id, serial);
                m.issue((service, serial), Pending(shell, who), shell);
            }
            compare(&l, &m, &ids, step);
            while let Some(n) = l.dropped(1) {
                assert!(m.notices.remove(&(service, n)));
            }
            assert!(m.notices.is_empty());
            for s in 0..SLOTS {
                if l.thing(0, s) == Thing::Cut {
                    l.close(0, s);
                }
            }
        }
    }
    eprintln!("action counts {steps:?}");
    assert!(steps.iter().all(|&n| n > 10));
}

#[test]
fn queued_question_cannot_follow_a_reused_entry() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    setup(&mut l);
    let (client, _) = launch(&mut l, 1, 2);
    let src = l.make_shared(1, 5).unwrap();
    let req = l.hand(1, src, client).unwrap();
    let old = l.thing(2, req);
    l.close(1, src);
    l.ask(2, req, None, 0).unwrap();
    l.close(2, req);
    assert_eq!(l.dropped(1), Some(5));
    let six = l.make(1, 6).unwrap();
    let replacement = l.hand(1, six, client).unwrap();
    assert_eq!(l.thing(2, replacement), old);
    assert_eq!(l.take(1, 2), Err(Refusal::NotWaiting));
    assert_eq!(l.wait(2), Wait::Closed);
    assert_eq!(l.next(1), None);
}

#[test]
fn queued_close_matches_both_maker_and_entry_but_not_slot() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    setup(&mut l);
    let (client, _) = launch(&mut l, 1, 2);
    let a = l.make_shared(1, 7).unwrap();
    let b = l.make_shared(1, 8).unwrap();
    let req = l.hand(1, a, client).unwrap();
    let other = l.hand(1, b, client).unwrap();
    let own = l.make_shared(2, 7).unwrap();
    l.ask(2, req, None, 0).unwrap();
    let waiting = l.wait(2);
    let dup = l.hand(1, a, client).unwrap();
    l.close(2, own);
    l.close(2, other);
    let (helper, _) = launch(&mut l, 2, 3);
    l.hand(2, req, helper).unwrap(); // a copy keeps the question
    assert_eq!(l.wait(2), waiting);
    l.close(2, dup);
    assert_eq!(l.wait(2), Wait::Closed);
    assert_eq!(l.thing(2, req), l.thing(1, a));
    l.stop_waiting(2);
    l.ask(2, req, None, 1).unwrap();
    let token = l.take(1, 2).unwrap();
    l.close(2, req);
    assert_eq!(l.answer(1, 2, token.serial, None), Ok(None));
}

#[test]
fn queued_selection_closes_only_on_a_successful_move() {
    for start in [true, false] {
        let mut tables = Tables::new();
        let mut l = tables.lines();
        let desk = setup(&mut l);
        let target = l.reserve(0, 2).unwrap();
        let (other, _) = launch(&mut l, 0, 3);
        let file = select(&mut l, desk, target, 8);
        l.ask(0, file, None, 1).unwrap();
        assert_eq!(l.hand(0, file, other), Err(Refusal::NotAllowed));
        assert_eq!(l.next(1), Some(0));
        if start {
            l.start_with(0, target, file).unwrap();
        } else {
            l.start(0, target).unwrap();
            l.hand(0, file, target).unwrap();
        }
        assert_eq!(l.wait(0), Wait::Closed);
        assert_eq!(l.take(1, 0), Err(Refusal::NotWaiting));
    }
}

#[test]
fn queued_loan_is_tied_to_one_slot_even_with_copies() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    let desk = setup(&mut l);
    let loan = l.make_shared(0, 3).unwrap();
    let other = l.make_shared(0, 3).unwrap();
    l.ask(0, desk, Some(loan), 1).unwrap();
    l.close(0, other);
    assert_eq!(l.next(1), Some(0));
    l.close(0, loan);
    assert_eq!(l.make_shared(0, 4), Ok(loan));
    assert_eq!(l.take(1, 0), Err(Refusal::NotWaiting));
    assert_eq!(l.wait(0), Wait::Closed);
    assert_eq!(l.thing(1, 0), Thing::Empty);
}

#[test]
fn queued_loan_closes_on_cut_or_expiry_before_slot_reuse() {
    for cut in [true, false] {
        let mut tables = Tables::new();
        let mut l = tables.lines();
        let desk = setup(&mut l);
        let (_, child) = launch(&mut l, 0, 2);
        let src = l.make_shared(2, 3).unwrap();
        let loan = l.put(0, l.thing(2, src)).unwrap();
        l.ask(0, desk, Some(loan), 1).unwrap();
        if cut {
            l.cut(2, 3).unwrap();
        } else {
            l.leave(2);
        }
        assert_eq!(l.thing(0, loan), Thing::Cut);
        assert_eq!(l.wait(0), Wait::Closed);
        assert_eq!(l.next(1), None);
        assert_ne!(l.put(0, Thing::Clock), Some(loan));
        l.close(0, loan);
        assert_eq!(l.make_shared(0, 4), Ok(loan));
        assert_eq!(l.take(1, 0), Err(Refusal::NotWaiting));
        assert_eq!(l.thing(0, child), Thing::Child { place: 2 });
    }
}

#[test]
fn same_slot_for_question_and_loan_before_and_after_take() {
    for taken in [true, false] {
        let mut tables = Tables::new();
        let mut l = tables.lines();
        setup(&mut l);
        let src = l.make_shared(1, 3).unwrap();
        let both = l.put(0, l.thing(1, src)).unwrap();
        l.ask(0, both, Some(both), 0).unwrap();
        if taken {
            let q = l.take(1, 0).unwrap();
            assert_eq!(l.thing(1, q.lent.unwrap()), l.thing(0, both));
            l.close(0, both);
            l.cut(1, 3).unwrap();
            assert_eq!(l.answer(1, 0, q.serial, None), Ok(None));
        } else {
            l.close(0, both);
            assert_eq!(l.wait(0), Wait::Closed);
            assert_eq!(l.take(1, 0), Err(Refusal::NotWaiting));
        }
    }
}

// A private request from the shell to a particular child.
fn request(l: &mut Lines, client: Id, number: u64) -> usize {
    let src = l.make(0, number).unwrap();
    l.hand(0, src, client).unwrap()
}

fn lend_to(l: &mut Lines, from: usize, to: usize, slot: usize) -> usize {
    let shared = l.make_shared(to, 80).unwrap();
    let via = l.put(from, l.thing(to, shared)).unwrap();
    l.ask(from, via, Some(slot), 1).unwrap();
    let q = l.take(to, from).unwrap();
    l.answer(to, from, q.serial, None).unwrap();
    q.lent.unwrap()
}

#[test]
fn bound_answers_require_the_same_client_and_are_copied() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    setup(&mut l);
    let (x, _) = launch(&mut l, 0, 2);
    let (y, _) = launch(&mut l, 0, 3);
    let for_x = request(&mut l, x, 1);
    let for_y = request(&mut l, y, 2);
    assert_eq!(l.put(3, l.thing(2, for_x)), None);
    let gift = lend_to(&mut l, 2, 0, for_x);
    let shared = l.make_shared(0, 9).unwrap();
    let open = l.put(3, l.thing(0, shared)).unwrap();
    let (_, helper) = launch(&mut l, 3, 4);
    let child = l.reserve(3, 5).unwrap();
    for via in [for_y, open] {
        l.ask(3, via, None, 2).unwrap();
        let q = l.take(0, 3).unwrap();
        assert_eq!(l.answer(0, 3, q.serial, Some(gift)), Err(Refusal::NotAllowed));
        let copy = l.answer(0, 3, q.serial, Some(shared)).unwrap().unwrap();
        assert_eq!(l.scope(3, copy), Ok(Scope::Shared));
        assert_eq!(l.scope(0, shared), Ok(Scope::Shared));
    }
    // A Pending reply is for a selection, even if the service holds For(x).
    let service_gift = lend_to(&mut l, 2, 4, for_x);
    l.ask_for(3, helper, child, 3).unwrap();
    let q = l.take(4, 3).unwrap();
    assert_eq!(l.answer(4, 3, q.serial, Some(service_gift)), Err(Refusal::NotAllowed));
    l.answer(4, 3, q.serial, None).unwrap();
    l.ask(2, for_x, None, 4).unwrap();
    let q = l.take(0, 2).unwrap();
    let copy = l.answer(0, 2, q.serial, Some(gift)).unwrap().unwrap();
    assert_eq!(l.scope(0, gift), Ok(Scope::For(x)));
    assert_eq!(l.scope(2, copy), Ok(Scope::For(x)));
    assert_eq!(l.thing(0, gift), l.thing(2, copy));
}

#[test]
fn pending_answer_checks_both_request_scope_and_actual_recipient() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    let desk = setup(&mut l);
    let (x, _) = launch(&mut l, 0, 2);
    let (y, _) = launch(&mut l, 0, 3);
    let (helper, _) = launch(&mut l, 2, 4);
    let for_x = request(&mut l, x, 5);
    let for_y = request(&mut l, y, 6);
    let helper_via_x = l.hand(2, for_x, helper).unwrap();
    let x_via_y = lend_to(&mut l, 3, 2, for_y);
    let y_via_x = lend_to(&mut l, 2, 3, for_x);
    let file = select(&mut l, desk, x, 7);
    for (asker, via) in [(4, helper_via_x), (2, x_via_y), (3, y_via_x)] {
        l.ask(asker, via, None, 1).unwrap();
        let q = l.take(0, asker).unwrap();
        assert_eq!(l.answer(0, asker, q.serial, Some(file)), Err(Refusal::NotAllowed));
        assert_eq!(l.scope(0, file), Ok(Scope::Pending(x)));
        l.answer(0, asker, q.serial, None).unwrap();
    }
    l.ask(2, for_x, None, 2).unwrap();
    let q = l.take(0, 2).unwrap();
    let received = l.answer(0, 2, q.serial, Some(file)).unwrap().unwrap();
    assert_eq!(l.scope(2, received), Ok(Scope::For(x)));
    assert_eq!(l.thing(0, file), Thing::Empty);
}

#[test]
fn running_child_and_queued_selection_are_checked_separately() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    let desk = setup(&mut l);
    let (x, child) = launch(&mut l, 0, 2);
    let other = l.reserve(1, 3).unwrap();
    assert_eq!(l.cancel(0, x), Err(Refusal::NotAllowed));
    assert_eq!(l.start(0, x), Err(Refusal::NotAllowed));
    l.close(0, child);
    assert_eq!(l.thing(0, child), Thing::Child { place: 2 });
    assert_eq!(l.ask_for(0, desk, other, 1), Err(Refusal::NotAllowed));
    let a = l.make_shared(1, 9).unwrap();
    let shared = l.put(0, l.thing(1, a)).unwrap();
    assert_eq!(l.ask_for(0, shared, x, 2), Err(Refusal::NotAllowed));
    assert_eq!(l.wait(0), Wait::Nothing);
    l.ask_for(0, desk, x, 3).unwrap();
    l.leave(2);
    assert_eq!(l.wait(0), Wait::Closed);
    assert_eq!(l.next(1), None);
    assert_eq!(l.take(1, 0), Err(Refusal::NotWaiting));
    assert_eq!(l.start(0, x), Err(Refusal::NotAllowed));
    assert_eq!(l.ask_for(0, desk, x, 4), Err(Refusal::NotAllowed));
}

#[test]
fn one_root_ends_a_deep_tree_in_either_place_order() {
    for chain in [[1, 2, 3, 4, 5], [5, 4, 3, 2, 1]] {
        let mut tables = Tables::new();
        let mut l = tables.lines();
        l.enter(0);
        let mut parent = 0;
        for place in chain {
            launch(&mut l, parent, place);
            parent = place;
        }
        // Only the reserved leaf can be cancelled. A running root cannot.
        let leaf = l.reserve(parent, 63).unwrap();
        l.cancel(parent, leaf).unwrap();
        assert_eq!(l.identity(63), None);
        let next = l.reserve(parent, 63).unwrap();
        assert_ne!(leaf, next);
        l.leave(chain[0]);
        for place in chain.into_iter().chain([63]) {
            assert_eq!(l.identity(place), None);
        }
        l.reserve(0, 63).unwrap();
    }
}

#[test]
fn collected_children_free_family_capacity_and_legacy_children_count() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    setup(&mut l);
    for place in 2..40 {
        let (_, child) = launch(&mut l, 1, place);
        l.leave(place);
        l.close(1, child);
    }
    for place in 2..=17 {
        l.enter(place);
        assert_eq!(l.put(1, Thing::Child { place }).is_some(), place <= 16);
    }
    assert_eq!(l.reserve(2, 18), Err(Refusal::Full));
    assert_eq!(l.put(0, Thing::Child { place: 0 }), None);
    assert_eq!(l.put(0, Thing::Child { place: 18 }), None);
    l.enter(20);
    l.reserve(20, 21).unwrap();
    assert_eq!(l.put(0, Thing::Child { place: 20 }), None);
}

#[test]
fn maker_refusals_and_last_row_leave_no_partial_entry() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    l.enter(63);
    assert_eq!(l.make(63, 0), Err(Refusal::NotAllowed));
    let shared = l.make_shared(63, 1).unwrap();
    assert_eq!(l.make(63, 1), Err(Refusal::NotAllowed));
    while l.put(63, Thing::Clock).is_some() {}
    assert_eq!(l.make(63, 2), Err(Refusal::Full));
    assert_eq!(l.entries[63][1], Entry::Free);
    l.close(63, shared);
    l.cut(63, 1).unwrap(); // a shared notice may be withdrawn
    for n in 1..=255 {
        let slot = l.make(63, n).unwrap();
        l.close(63, slot);
    }
    assert_eq!(l.cut(63, 255), Err(Refusal::NotAllowed));
    let slot = l.make_shared(63, 256).unwrap();
    assert_eq!(l.thing(63, slot), Thing::Line { to: 63, entry: 255 });
    assert_eq!(l.make(63, 256), Err(Refusal::NotAllowed));
    l.cut(63, 256).unwrap();
    assert_eq!(l.thing(63, slot), Thing::Cut);
    assert_eq!(l.entries[63][255], Entry::Free);
    for n in 1..=255 {
        assert_eq!(l.dropped(63), Some(n));
    }
    assert_eq!(l.dropped(63), None);
}

#[test]
fn asked_edges_count_in_long_chains_and_ties_use_first_place() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    for p in 0..PLACES {
        l.enter(p);
        l.make_shared(p, 1).unwrap();
    }
    for p in (0..63).rev() {
        let slot = l.put(p, l.thing(p + 1, 0)).unwrap();
        assert_eq!(l.ask(p, slot, None, 1), Ok(p + 1));
        l.take(p + 1, p).unwrap();
    }
    let back = l.put(63, l.thing(0, 0)).unwrap();
    assert_eq!(l.ask(63, back, None, 0), Err(Refusal::Circle));
    l.stop_waiting(0);
    l.ask(63, back, None, 1).unwrap();
    assert_eq!(l.next(0), Some(63));
    l.stop_waiting(1);
    let tie = l.put(1, l.thing(0, 0)).unwrap();
    l.ask(1, tie, None, 1).unwrap();
    assert_eq!(l.next(0), Some(1));
}

#[test]
fn closed_seats_and_private_questions_are_refused() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    l.enter(0);
    assert_eq!(l.put(1, Thing::Clock), None);
    assert_eq!(l.make(1, 1), Err(Refusal::Closed));
    assert_eq!(l.reserve(1, 2), Err(Refusal::Closed));
    assert_eq!(l.ask(1, 0, None, 1), Err(Refusal::Closed));
    let fresh = l.make(0, 1).unwrap();
    assert_eq!(l.ask(0, fresh, None, 1), Err(Refusal::NotAllowed));
    assert_eq!(l.wait(0), Wait::Nothing);
}

#[test]
fn selection_reply_that_moves_a_pending_line_closes_the_senders_question() {
    let mut tables = Tables::new();
    let mut l = tables.lines();
    let desk = setup(&mut l);
    let (x, _) = launch(&mut l, 0, 2);
    let file = select(&mut l, desk, x, 7);
    let via = request(&mut l, x, 5);
    l.ask(2, via, None, 1).unwrap();
    let q = l.take(0, 2).unwrap();
    l.ask(0, file, None, 2).unwrap();
    l.answer(0, 2, q.serial, Some(file)).unwrap();
    assert_eq!(l.wait(0), Wait::Closed);
    assert_eq!(l.take(1, 0), Err(Refusal::NotWaiting));
}

#[test]
fn loan_scope_ends_while_its_maker_and_the_service_stay() {
    for taken in [false, true] {
        let mut tables = Tables::new();
        let mut l = tables.lines();
        let desk = setup(&mut l);
        let (x, _) = launch(&mut l, 0, 2);
        let source = request(&mut l, x, 5);
        let loan = lend_to(&mut l, 2, 0, source);
        l.ask(0, desk, Some(loan), 2).unwrap();
        let token = taken.then(|| l.take(1, 0).unwrap());
        l.leave(2);
        assert_eq!(l.thing(0, loan), Thing::Cut);
        if let Some(q) = token {
            assert_eq!(l.thing(1, q.lent.unwrap()), Thing::Cut);
            assert_eq!(l.answer(1, 0, q.serial, None), Ok(None));
        } else {
            assert_eq!(l.wait(0), Wait::Closed);
            assert_eq!(l.take(1, 0), Err(Refusal::NotWaiting));
        }
    }
}

#[test]
fn last_and_first_places_count_towards_the_family_limit() {
    for end in [0, 63] {
        let mut tables = Tables::new();
        let mut l = tables.lines();
        l.enter(32);
        launch(&mut l, 32, 1);
        for place in 2..=15 {
            launch(&mut l, 1, place);
        }
        let last = l.reserve(1, end).unwrap();
        assert_eq!(l.reserve(1, 16), Err(Refusal::Full));
        l.cancel(1, last).unwrap();
        l.reserve(1, 16).unwrap();
    }
}
