//! Section 3 over many steps. The model names containers and lines by birth.
//! Translate birth keys to real IDs only at the API and comparison boundary.
//! Questions stay in flight while unrelated work, cancellation and exits run.
//! Compare success or refusal, slots, entries and waits after each step.
//! Named cases in lifetime.rs check the particular refusal reasons.
use lines::*;
use std::collections::{BTreeMap, BTreeSet};
type Key = usize;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Life {
    Private,
    Shared,
    For(Key),
    Pending(Key, Key),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Object {
    Grant(Key),
    Cut,
    Child(Key),
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Queued,
    Taken(u64),
    Closed,
}

#[derive(Clone, Copy, Debug)]
struct Ask {
    to: Key,
    via: Option<Key>,
    lend: Option<(usize, Key)>,
    order: u64,
    scope: Option<Life>,
    phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Status {
    Reserved,
    Running,
    Ended,
}

#[derive(Clone, Debug)]
struct Container {
    place: usize,
    status: Status,
    parent: Option<Key>,
    family: Key,
    slots: BTreeMap<usize, Object>,
    ask: Option<Ask>,
}

#[derive(Clone, Copy, Debug)]
struct Line {
    maker: Key,
    n: u64,
    life: Life,
}

#[derive(Default)]
struct World {
    next: Key,
    containers: BTreeMap<Key, Container>,
    lines: BTreeMap<Key, Line>,
    told: BTreeMap<(Key, u64), bool>,
    taken: BTreeMap<usize, u64>,
}

impl World {
    fn at(&self, p: usize) -> Option<Key> {
        self.containers.iter().find(|x| x.1.place == p).map(|x| *x.0)
    }
    fn runs(&self, u: Key) -> bool {
        self.containers.get(&u).is_some_and(|c| c.status == Status::Running)
    }
    fn alive(&self, u: Key) -> bool {
        self.containers.get(&u).is_some_and(|c| c.status != Status::Ended)
    }
    fn room(&self, u: Key) -> Option<usize> {
        (0..SLOTS).find(|s| !self.containers[&u].slots.contains_key(s))
    }
    fn family_size(&self, f: Key, but: Key) -> usize {
        self.containers.iter().filter(|x| x.1.family == f && *x.0 != but).count()
    }
    fn holders(&self, l: Key) -> usize {
        self.containers.values().flat_map(|c| c.slots.values()).filter(|o| **o == Object::Grant(l)).count()
    }
    fn birth(&mut self, place: usize, parent: Option<Key>, status: Status) -> Key {
        self.next += 1;
        let u = self.next;
        let family = match parent {
            Some(p) if self.containers[&p].parent.is_some() => self.containers[&p].family,
            _ => u,
        };
        self.containers
            .insert(u, Container { place, status, parent, family, slots: BTreeMap::new(), ask: None });
        u
    }
    fn kid(&self, p: Key, t: Key) -> bool {
        self.alive(t) && self.containers[&t].parent == Some(p)
    }
    fn reserve(&mut self, p: Key, place: usize) -> Option<Key> {
        if self.at(place).is_some() {
            return None;
        }
        if self.containers[&p].parent.is_some() && self.family_size(self.containers[&p].family, 0) >= 16 {
            return None;
        }
        Some(self.birth(place, Some(p), Status::Reserved))
    }
    fn kill_line(&mut self, l: Key, tell: bool) {
        for c in self.containers.values_mut() {
            for o in c.slots.values_mut() {
                if *o == Object::Grant(l) {
                    *o = Object::Cut
                }
            }
            if let Some(a) = &mut c.ask {
                if a.phase == Phase::Queued && (a.via == Some(l) || a.lend.is_some_and(|(_, id)| id == l)) {
                    a.phase = Phase::Closed
                }
            }
        }
        let x = self.lines.remove(&l).unwrap();
        if tell {
            assert!(self.told.insert((x.maker, x.n), x.life == Life::Shared).is_none())
        }
    }
    fn end(&mut self, roots: &[Key]) {
        let mut g: BTreeSet<Key> = roots.iter().copied().collect();
        loop {
            let more: Vec<Key> = self
                .containers
                .iter()
                .filter(|x| !g.contains(x.0) && x.1.parent.is_some_and(|p| g.contains(&p)))
                .map(|x| *x.0)
                .collect();
            if more.is_empty() {
                break;
            }
            g.extend(more)
        }
        for u in &g {
            let keep = self.containers[u].status != Status::Reserved
                && self.containers[u].parent.is_some_and(|p| !g.contains(&p));
            let c = self.containers.get_mut(u).unwrap();
            c.slots.clear();
            c.ask = None;
            if keep {
                c.status = Status::Ended
            } else {
                self.containers.remove(u);
            }
        }
        let dead = |l: Life| match l {
            Life::For(x) => g.contains(&x),
            Life::Pending(o, t) => g.contains(&o) || g.contains(&t),
            _ => false,
        };
        for (id, l) in self.lines.clone() {
            if g.contains(&l.maker) {
                self.kill_line(id, false)
            } else if dead(l.life) || self.holders(id) == 0 {
                self.kill_line(id, true)
            }
        }
        self.told.retain(|k, _| !g.contains(&k.0));
        for c in self.containers.values_mut() {
            if let Some(a) = &mut c.ask {
                if a.phase == Phase::Closed {
                    continue;
                }
                if g.contains(&a.to) {
                    a.phase = Phase::Closed
                } else if a.scope.is_some_and(dead) {
                    a.scope = None;
                    if a.phase == Phase::Queued {
                        a.phase = Phase::Closed
                    }
                }
            }
        }
    }
    fn release(&mut self, u: Key, slot: usize) {
        let c = self.containers.get_mut(&u).unwrap();
        let old = c.slots.remove(&slot);
        if let Some(a) = &mut c.ask {
            if a.phase == Phase::Queued
                && (old == a.via.map(Object::Grant) || a.lend.is_some_and(|(s, _)| s == slot))
            {
                a.phase = Phase::Closed;
            }
        }
    }
    fn close(&mut self, u: Key, s: usize) {
        match self.containers[&u].slots.get(&s).copied() {
            None => {}
            Some(Object::Child(k)) => {
                if self.containers[&k].status == Status::Ended {
                    self.containers.remove(&k);
                    self.release(u, s);
                }
            }
            Some(o) => {
                self.release(u, s);
                if let Object::Grant(l) = o {
                    if self.holders(l) == 0 {
                        self.kill_line(l, true)
                    }
                }
            }
        }
    }
    fn put(&mut self, u: Key, o: Object) -> usize {
        let s = self.room(u).unwrap();
        self.containers.get_mut(&u).unwrap().slots.insert(s, o);
        s
    }
    fn make(&mut self, u: Key, n: u64, open: bool) -> Option<usize> {
        if n == 0 {
            return None;
        }
        let same = self.lines.iter().find(|x| x.1.maker == u && x.1.n == n).map(|x| (*x.0, x.1.life));
        if let Some((id, life)) = same {
            if !(open && life == Life::Shared) {
                return None;
            }
            self.room(u)?;
            return Some(self.put(u, Object::Grant(id)));
        }
        if let Some(sh) = self.told.get(&(u, n)) {
            if !(open && *sh) {
                return None;
            }
        }
        self.room(u)?;
        self.told.remove(&(u, n));
        self.next += 1;
        let id = self.next;
        self.lines.insert(id, Line { maker: u, n, life: if open { Life::Shared } else { Life::Private } });
        Some(self.put(u, Object::Grant(id)))
    }
    fn held(&self, u: Key, s: usize) -> Option<(Key, Line)> {
        match self.containers[&u].slots.get(&s) {
            Some(Object::Grant(l)) => Some((*l, self.lines[l])),
            _ => None,
        }
    }
    // A move changes the lifetime. A copy preserves it.
    fn can_hand(&self, p: Key, s: usize, t: Key) -> Option<bool> {
        let (_, l) = self.held(p, s)?;
        match l.life {
            Life::Private => Some(true),
            Life::Pending(_, x) => (x == t).then_some(true),
            _ => Some(false),
        }
    }
    fn hand(&mut self, p: Key, s: usize, t: Key) -> Option<usize> {
        if !self.kid(p, t) || !self.runs(t) {
            return None;
        }
        self.give(p, s, t)
    }
    fn give(&mut self, p: Key, s: usize, t: Key) -> Option<usize> {
        let mv = self.can_hand(p, s, t)?;
        self.room(t)?;
        let id = self.held(p, s).unwrap().0;
        if mv {
            self.lines.get_mut(&id).unwrap().life = Life::For(t);
            self.release(p, s);
        }
        Some(self.put(t, Object::Grant(id)))
    }
    fn start(&mut self, p: Key, t: Key, gift: Option<usize>) -> Option<(usize, usize)> {
        if !self.kid(p, t) || self.runs(t) {
            return None;
        }
        let h = self.room(p)?;
        let out = match gift {
            Some(s) => self.give(p, s, t)?,
            None => 0,
        };
        self.containers.get_mut(&t).unwrap().status = Status::Running;
        self.containers.get_mut(&p).unwrap().slots.insert(h, Object::Child(t));
        Some((h, out))
    }
    fn lendable(&self, u: Key, s: usize) -> bool {
        matches!(self.held(u, s), Some((_, Line { life: Life::Shared | Life::For(_), .. })))
    }
    fn ask(&mut self, u: Key, s: usize, lend: Option<usize>, target: Option<Key>, order: u64) -> bool {
        let (to, via, scope) = match self.containers[&u].slots.get(&s) {
            Some(Object::Child(k)) => (
                *k,
                None,
                match target {
                    Some(t) => {
                        if !self.kid(u, t) {
                            return false;
                        }
                        Life::Pending(u, t)
                    }
                    None => Life::Shared,
                },
            ),
            Some(Object::Grant(l)) if target.is_none() => {
                let x = self.lines[l];
                if x.life == Life::Private {
                    return false;
                }
                (x.maker, Some(*l), x.life)
            }
            _ => return false,
        };
        if lend.is_some_and(|s| !self.lendable(u, s)) || !self.runs(to) {
            return false;
        }
        let mut a = to;
        loop {
            if a == u {
                return false;
            }
            match self.containers[&a].ask {
                Some(Ask { to, phase: Phase::Queued | Phase::Taken(_), .. }) => a = to,
                _ => break,
            }
        }
        // Keep the original object as well as the slot. A replacement cannot
        // satisfy the loan, even when the replacement would be lendable.
        let lend = lend.map(|s| (s, self.held(u, s).unwrap().0));
        self.containers.get_mut(&u).unwrap().ask =
            Some(Ask { to, via, lend, order, scope: Some(scope), phase: Phase::Queued });
        true
    }
    fn take(&mut self, w: Key, u: Key) -> Option<(u64, u64, Option<usize>)> {
        let a = self.containers[&u].ask?;
        if a.phase != Phase::Queued || a.to != w {
            return None;
        }
        let n = a.via.map_or(0, |l| self.lines[&l].n);
        let lent = match a.lend {
            None => None,
            Some((s, id)) => {
                assert_eq!(self.held(u, s).unwrap().0, id);
                self.room(w)?;
                Some(self.put(w, Object::Grant(id)))
            }
        };
        let pl = self.containers[&u].place;
        let k = self.taken.entry(pl).or_default();
        *k += 1;
        let k = *k;
        self.containers.get_mut(&u).unwrap().ask.as_mut().unwrap().phase = Phase::Taken(k);
        Some((n, k, lent))
    }
    fn answer(&mut self, w: Key, u: Key, serial: u64, lend: Option<usize>) -> Option<Option<usize>> {
        let a = self.containers.get(&u)?.ask?;
        if a.to != w || a.phase != Phase::Taken(serial) {
            return None;
        }
        let mut r = None;
        if let Some(s) = lend {
            let scope = a.scope?;
            let (id, l) = self.held(w, s)?;
            let (mv, life) = match (l.life, scope) {
                (Life::Shared, _) => (false, l.life),
                (Life::Private, Life::For(_) | Life::Pending(..)) => (true, scope),
                (Life::For(x), Life::For(y)) if x == y => (false, l.life),
                (Life::Pending(_, t), Life::For(y)) if t == y && t == u => (true, scope),
                _ => return None,
            };
            self.room(u)?;
            if mv {
                self.lines.get_mut(&id).unwrap().life = life;
                self.release(w, s);
            }
            r = Some(self.put(u, Object::Grant(id)));
        }
        self.containers.get_mut(&u).unwrap().ask = None;
        Some(r)
    }
    fn cut(&mut self, u: Key, n: u64) -> bool {
        if let Some(id) = self.lines.iter().find(|x| x.1.maker == u && x.1.n == n).map(|x| *x.0) {
            self.kill_line(id, false);
            return true;
        }
        if self.told.get(&(u, n)) == Some(&true) {
            self.told.remove(&(u, n));
            return true;
        }
        false
    }
}
struct Tables {
    slots: Box<[[Thing; SLOTS]; PLACES]>,
    entries: Box<[[Entry; LINES]; PLACES]>,
    seats: [Seat; PLACES],
}

fn same(l: &Lines, w: &World, ids: &BTreeMap<Key, Id>, tag: &str) {
    for p in 0..PLACES {
        let u = w.at(p);
        assert_eq!(l.seats[p].open, u.is_some_and(|u| w.runs(u)), "{tag} open {p}");
        assert_eq!(l.seats[p].asked, w.taken.get(&p).copied().unwrap_or(0), "{tag} serial {p}");
        assert_eq!(l.identity(p), u.filter(|u| w.alive(*u)).map(|u| ids[&u]), "{tag}: identity {p}");
        let mut es = BTreeMap::new();
        for e in &l.entries[p] {
            match *e {
                Entry::Free => {}
                Entry::Held { number, scope } => assert!(es.insert(number, Some(scope)).is_none()),
                Entry::Dropped { number, shared } => {
                    assert_eq!(w.told.get(&(u.expect("dead maker"), number)), Some(&shared), "{tag}: notice");
                    assert!(es.insert(number, None).is_none())
                }
                Entry::Marked { .. } => panic!("{tag}: marked"),
            }
        }
        let Some(u) = u else {
            assert!(es.is_empty());
            assert!(l.slots[p].iter().all(|t| *t == Thing::Empty));
            assert_eq!(l.wait(p), Wait::Nothing);
            continue;
        };
        let want: BTreeMap<u64, Option<Scope>> = w
            .lines
            .values()
            .filter(|x| x.maker == u)
            .map(|x| {
                (
                    x.n,
                    Some(match x.life {
                        Life::Private => Scope::Fresh,
                        Life::Shared => Scope::Shared,
                        Life::For(x) => Scope::For(ids[&x]),
                        Life::Pending(_, t) => Scope::Pending(ids[&t]),
                    }),
                )
            })
            .chain(w.told.keys().filter(|k| k.0 == u).map(|k| (k.1, None)))
            .collect();
        assert_eq!(es, want, "{tag}: entries of {p}");
        for s in 0..SLOTS {
            let ok = match (l.slots[p][s], w.containers[&u].slots.get(&s)) {
                (Thing::Empty, None)
                | (Thing::Cut, Some(Object::Cut))
                | (Thing::Clock, Some(Object::Other)) => true,
                (Thing::Child { place }, Some(Object::Child(k))) => w.containers[k].place == place,
                (Thing::Line { to, entry }, Some(Object::Grant(x))) => {
                    let x = w.lines[x];
                    w.containers[&x.maker].place == to
                        && matches!(l.entries[to][entry], Entry::Held { number, .. } if number == x.n)
                }
                _ => false,
            };
            assert!(ok, "{tag}: slot {p}/{s} {:?} {:?}", l.slots[p][s], w.containers[&u].slots.get(&s));
        }
        let ok = match (l.wait(p), w.containers[&u].ask) {
            (Wait::Nothing, None) => true,
            (Wait::Closed, Some(Ask { phase: Phase::Closed, .. })) => true,
            (
                Wait::Asking { to, entry, lend, order },
                Some(Ask { to: t, via, lend: expected, order: o, phase: Phase::Queued, .. }),
            ) => {
                w.containers[&t].place == to
                    && o == order
                    && lend == expected.map(|(s, _)| s)
                    && expected.is_none_or(|(s, id)| w.containers[&u].slots[&s] == Object::Grant(id))
                    && via.is_none_or(|id| w.containers[&u].slots.values().any(|o| *o == Object::Grant(id)))
                    && match (via, entry) {
                        (None, None) => true,
                        (Some(id), Some(e)) => {
                            matches!(l.entries[to][e], Entry::Held { number, .. } if number == w.lines[&id].n)
                        }
                        _ => false,
                    }
            }
            (Wait::Asked { by }, Some(Ask { to: t, phase: Phase::Taken(k), .. })) => {
                w.containers[&t].place == by && k == l.seats[p].asked
            }
            _ => false,
        };
        assert!(ok, "{tag}: wait {p} {:?} {:?}", l.wait(p), w.containers[&u].ask);
    }
}

#[test]
fn compare_with_design() {
    let rounds = 400;
    let mut z = 0x9E37_79B9_7F4A_7C15u64;
    let mut r = move |n: usize| {
        z ^= z << 13;
        z ^= z >> 7;
        z ^= z << 17;
        ((z >> 20) % n as u64) as usize
    };
    // Each pair counts refusals and successes, or waits ended and continued.
    let mut coverage: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    for round in 0..rounds {
        let mut t = Tables {
            slots: vec![[Thing::Empty; SLOTS]; PLACES].try_into().unwrap(),
            entries: vec![[Entry::Free; LINES]; PLACES].try_into().unwrap(),
            seats: [Seat::EMPTY; PLACES],
        };
        let mut l = Lines { slots: &mut t.slots, entries: &mut t.entries, seats: &mut t.seats };
        let mut w = World::default();
        let mut ids: BTreeMap<Key, Id> = BTreeMap::new();
        let span = [6, 10, 24, 40][r(4)];
        let map: Vec<usize> = {
            let mut v: Vec<usize> = (0..PLACES).collect();
            for i in 1..PLACES {
                v.swap(i, r(i + 1));
            }
            v.truncate(span);
            v
        };
        let shell = w.birth(map[0], None, Status::Running);
        l.enter(map[0]);
        ids.insert(shell, l.identity(map[0]).unwrap());
        let mut order = 0;
        for step in 0..500 {
            let runs: Vec<Key> =
                w.containers.iter().filter(|x| x.1.status == Status::Running).map(|x| *x.0).collect();
            if runs.is_empty() {
                break;
            }
            let free: Vec<Key> = runs.iter().copied().filter(|u| w.containers[u].ask.is_none()).collect();
            if free.is_empty() {
                let u = runs[r(runs.len())];
                w.containers.get_mut(&u).unwrap().ask = None;
                l.stop_waiting(w.containers[&u].place);
                same(&l, &w, &ids, "stop");
                continue;
            }
            let owing: Vec<Key> = free
                .iter()
                .copied()
                .filter(|u| {
                    w.containers
                        .values()
                        .any(|c| c.ask.is_some_and(|a| a.to == *u && a.phase != Phase::Closed))
                })
                .collect();
            let u = if r(3) == 0 && free.contains(&shell) {
                shell
            } else if !owing.is_empty() && r(2) == 0 {
                owing[r(owing.len())]
            } else {
                free[r(free.len())]
            };
            let p = w.containers[&u].place;
            let full: Vec<usize> = w.containers[&u].slots.keys().copied().collect();
            let op = r(40);
            let name: &str;
            let label;
            let good;
            // Bias some rounds toward longer conversations and others toward full families.
            let calm = round % 2 == 0;
            let grow = round % 5 == 0;
            let op = if grow && r(2) == 0 {
                [0, 4][r(2)]
            } else if calm && matches!(op, 9 | 18 | 36 | 38) && r(6) != 0 {
                26 + r(10)
            } else {
                op
            };
            let lines: Vec<usize> = w.containers[&u]
                .slots
                .iter()
                .filter(|x| matches!(x.1, Object::Grant(_)))
                .map(|x| *x.0)
                .collect();
            let sels: Vec<usize> = lines
                .iter()
                .copied()
                .filter(|s| matches!(w.held(u, *s).unwrap().1.life, Life::Pending(..) | Life::For(_)))
                .collect();
            let cs: Vec<usize> = w.containers[&u]
                .slots
                .iter()
                .filter(|x| matches!(x.1, Object::Child(_)))
                .map(|x| *x.0)
                .collect();
            let slot = |r: &mut dyn FnMut(usize) -> usize| {
                if full.is_empty() || r(12) == 0 {
                    r(65)
                } else if matches!(op, 26..=28) && !cs.is_empty() {
                    cs[r(cs.len())]
                } else if op != 18 && !sels.is_empty() && r(2) == 0 {
                    sels[r(sels.len())]
                } else if op != 18 && !lines.is_empty() && r(2) == 0 {
                    lines[r(lines.len())]
                } else {
                    full[r(full.len())]
                }
            };
            let kids: Vec<Key> =
                w.containers.iter().filter(|x| x.1.parent == Some(u)).map(|x| *x.0).collect();
            let target = |r: &mut dyn FnMut(usize) -> usize| {
                if kids.is_empty() || r(8) == 0 {
                    1 + r(w.next)
                } else {
                    kids[r(kids.len())]
                }
            };
            match op {
                0..=3 => {
                    let q = map[r(map.len())];
                    let a = l.reserve(p, q);
                    let b = w.reserve(u, q);
                    if w.at(q).is_none() && b.is_none() {
                        coverage.entry("~family full".into()).or_default()[0] += 1
                    }
                    name = "reserve";
                    good = b.is_some();
                    if let (Ok(i), Some(b)) = (a, b) {
                        ids.insert(b, i);
                    }
                    assert_eq!(a.is_ok(), b.is_some(), "{round}/{step} reserve {a:?}");
                }
                4..=6 => {
                    let t = target(&mut r);
                    let Some(&i) = ids.get(&t) else { continue };
                    let b = w.start(u, t, None);
                    let a = l.start(p, i);
                    name = "start";
                    good = b.is_some();
                    assert_eq!(a.ok(), b.map(|b| b.0), "{round}/{step} start");
                }
                7 | 8 => {
                    let t = target(&mut r);
                    let s = slot(&mut r);
                    let Some(&i) = ids.get(&t) else { continue };
                    let b = w.start(u, t, Some(s));
                    let a = l.start_with(p, i, s);
                    name = "start_with";
                    good = b.is_some();
                    assert_eq!(a.ok(), b, "{round}/{step} start_with");
                }
                9 => {
                    let t = target(&mut r);
                    let Some(&i) = ids.get(&t) else { continue };
                    let b = w.kid(u, t) && !w.runs(t);
                    if b {
                        w.end(&[t])
                    }
                    let a = l.cancel(p, i);
                    name = "cancel";
                    good = b;
                    assert_eq!(a.is_ok(), b);
                }
                10..=13 => {
                    let t = target(&mut r);
                    let s = slot(&mut r);
                    let Some(&i) = ids.get(&t) else { continue };
                    let kind = w
                        .held(u, s)
                        .map(|x| match x.1.life {
                            Life::Private => "Private",
                            Life::Shared => "Shared",
                            Life::For(_) => "For",
                            Life::Pending(..) => "Pending",
                        })
                        .unwrap_or("none");
                    let b = w.hand(u, s, t);
                    let a = l.hand(p, s, i);
                    label = ["hand", kind].join(" ");
                    name = &label;
                    good = b.is_some();
                    assert_eq!(a.ok(), b, "{round}/{step} hand {kind}");
                }
                14..=16 => {
                    let k = r(9) as u64;
                    let b = w.make(u, k, false);
                    let a = l.make(p, k);
                    name = "make";
                    good = b.is_some();
                    assert_eq!(a.ok(), b, "{round}/{step} make");
                }
                17 => {
                    let k = r(9) as u64;
                    let b = w.make(u, k, true);
                    let a = l.make_shared(p, k);
                    name = "make_shared";
                    good = b.is_some();
                    assert_eq!(a.ok(), b, "{round}/{step} shared");
                }
                18 | 19 => {
                    let s = slot(&mut r);
                    w.close(u, s);
                    l.close(p, s);
                    name = "close";
                    good = true;
                }
                20..=25 => {
                    let s = slot(&mut r);
                    let lend = if r(3) == 0 { Some(slot(&mut r)) } else { None };
                    order += 1;
                    let kind = w
                        .held(u, s)
                        .map(|x| match x.1.life {
                            Life::Private => "Private",
                            Life::Shared => "Shared",
                            Life::For(_) => "For",
                            Life::Pending(..) => "Pending",
                        })
                        .unwrap_or("other");
                    let b = w.ask(u, s, lend, None, order);
                    if lend.is_some() {
                        coverage.entry("loan offered".into()).or_default()[b as usize] += 1;
                    }
                    let a = l.ask(p, s, lend, order);
                    label = ["ask", kind, if lend.is_some() { "lend" } else { "" }].join(" ");
                    name = &label;
                    good = b;
                    let dest = b.then(|| w.containers[&w.containers[&u].ask.unwrap().to].place);
                    assert_eq!(a.ok(), dest, "{round}/{step} ask {a:?}");
                }
                26..=28 => {
                    let s = slot(&mut r);
                    let t = target(&mut r);
                    order += 1;
                    let Some(&i) = ids.get(&t) else { continue };
                    let b = w.ask(u, s, None, Some(t), order);
                    let a = l.ask_for(p, s, i, order);
                    name = "ask_for";
                    good = b;
                    let dest = b.then(|| w.containers[&w.containers[&u].ask.unwrap().to].place);
                    assert_eq!(a.ok(), dest, "{round}/{step} ask_for {a:?}");
                }
                29..=31 => {
                    let want = w
                        .containers
                        .iter()
                        .filter(|x| x.1.ask.is_some_and(|a| a.phase == Phase::Queued && a.to == u))
                        .min_by_key(|x| x.1.ask.unwrap().order)
                        .map(|x| *x.0);
                    let got = l.next(p);
                    assert_eq!(got, want.map(|x| w.containers[&x].place));
                    let Some(k) = want else { continue };
                    let b = w.take(u, k);
                    let a = l.take(p, w.containers[&k].place);
                    if matches!(b, Some((_, _, Some(_)))) {
                        coverage.entry("loan received".into()).or_default()[1] += 1;
                    }
                    name = "take";
                    good = b.is_some();
                    assert_eq!(a.map(|t| (t.number, t.serial, t.lent)).ok(), b, "{round}/{step} take");
                    if b.is_none() {
                        same(&l, &w, &ids, "refused take");
                        w.containers.get_mut(&k).unwrap().ask = None;
                        l.stop_waiting(w.containers[&k].place);
                    }
                }
                32..=35 => {
                    let who: Vec<(Key, u64)> = w
                        .containers
                        .iter()
                        .filter_map(|x| match x.1.ask {
                            Some(Ask { to, phase: Phase::Taken(s), .. }) if to == u => Some((*x.0, s)),
                            _ => None,
                        })
                        .collect();
                    if who.is_empty() {
                        continue;
                    }
                    let (k, s) = who[r(who.len())];
                    let s = if r(10) == 0 { s - 1 } else { s };
                    let lend = if r(4) != 0 { Some(slot(&mut r)) } else { None };
                    let sc = w.containers[&k].ask.unwrap().scope;
                    let kind = lend.and_then(|s| w.held(u, s)).map(|x| x.1.life);
                    let f = |l: Option<Life>| match l {
                        None => "none",
                        Some(Life::Private) => "Private",
                        Some(Life::Shared) => "Shared",
                        Some(Life::For(_)) => "For",
                        Some(Life::Pending(..)) => "Pending",
                    };
                    let b = w.answer(u, k, s, lend);
                    if kind.is_some() {
                        coverage.entry("line offered in reply".into()).or_default()[b.is_some() as usize] +=
                            1;
                    }
                    let a = l.answer(p, w.containers[&k].place, s, lend);
                    label = ["answer", f(kind), "via", f(sc)].join(" ");
                    name = &label;
                    good = b.is_some();
                    assert_eq!(a.ok(), b, "{round}/{step} {name}");
                }
                36 => {
                    let k = r(9) as u64;
                    let b = w.cut(u, k);
                    let a = l.cut(p, k);
                    name = "cut";
                    good = b;
                    assert_eq!(a.is_ok(), b);
                }
                37 => {
                    let a = l.dropped(p);
                    let had = w.told.keys().any(|k| k.0 == u);
                    name = "dropped";
                    good = had;
                    assert_eq!(a.is_some(), had);
                    if let Some(k) = a {
                        assert!(w.told.remove(&(u, k)).is_some())
                    }
                }
                38 => {
                    let mut roots = vec![runs[r(runs.len())]];
                    if r(3) == 0 {
                        roots.push(runs[r(runs.len())])
                    }
                    if roots.contains(&shell) && r(6) != 0 {
                        continue;
                    }
                    if roots.len() == 2 && roots[0] != roots[1] {
                        coverage.entry("two roots".into()).or_default()[1] += 1;
                    }
                    let pending: Vec<_> = w
                        .containers
                        .iter()
                        .filter_map(|(id, c)| {
                            let a = c.ask?;
                            match a.phase {
                                Phase::Queued => Some((*id, "queued at exit")),
                                Phase::Taken(_) => Some((*id, "taken at exit")),
                                Phase::Closed => None,
                            }
                        })
                        .collect();
                    let mut g = [false; PLACES];
                    for x in &roots {
                        g[w.containers[x].place] = true
                    }
                    let b = roots.len();
                    if b == 1 {
                        l.leave(w.containers[&roots[0]].place)
                    } else {
                        l.leave_set(&g)
                    }
                    w.end(&roots);
                    for (id, state) in pending {
                        let continues = w
                            .containers
                            .get(&id)
                            .and_then(|c| c.ask)
                            .is_some_and(|a| a.phase != Phase::Closed);
                        coverage.entry(state.into()).or_default()[continues as usize] += 1;
                    }
                    if w.containers.values().any(|c| c.status == Status::Ended) {
                        coverage.entry("uncollected".into()).or_default()[1] += 1;
                    }
                    name = if b == 1 { "leave" } else { "leave_set 2" };
                    good = true;
                }
                _ => {
                    match r(3) {
                        0 => {
                            let q = map[r(map.len())];
                            let was = w.at(q);
                            l.enter(q);
                            name = "enter";
                            good = was.is_none();
                            if good {
                                let x = w.birth(q, None, Status::Running);
                                ids.insert(x, l.identity(q).unwrap());
                            }
                        }
                        1 => {
                            // legacy child
                            let q = map[r(map.len())];
                            let k = w.at(q);
                            let b = k.filter(|&k| {
                                k != u
                                    && w.runs(k)
                                    && w.containers[&k].parent.is_none()
                                    && !w.containers.values().any(|c| c.parent == Some(k))
                                    && w.room(u).is_some()
                                    && (w.containers[&u].parent.is_none()
                                        || w.family_size(w.containers[&u].family, k) < 16)
                            });
                            let a = l.put(p, Thing::Child { place: q });
                            name = "put child";
                            good = b.is_some();
                            assert_eq!(a.is_some(), good, "{round}/{step} adopt");
                            if let Some(k) = b {
                                let f = if w.containers[&u].parent.is_none() {
                                    k
                                } else {
                                    w.containers[&u].family
                                };
                                w.put(u, Object::Child(k));
                                let c = w.containers.get_mut(&k).unwrap();
                                c.parent = Some(u);
                                c.family = f;
                            }
                        }
                        _ => {
                            if r(12) == 0 {
                                while w.room(u).is_some() {
                                    w.put(u, Object::Other);
                                    l.put(p, Thing::Clock).unwrap();
                                }
                                name = "fill";
                                good = true;
                            } else {
                                let s = slot(&mut r);
                                let k = free[r(free.len())];
                                let b = w
                                    .held(u, s)
                                    .filter(|x| x.1.life == Life::Shared)
                                    .filter(|_| w.room(k).is_some())
                                    .map(|x| w.put(k, Object::Grant(x.0)));
                                let th = l.thing(p, s);
                                if !matches!(th, Thing::Line { .. }) {
                                    continue;
                                }
                                let a = l.put(w.containers[&k].place, th);
                                name = "put line";
                                good = b.is_some();
                                assert_eq!(a, b);
                            }
                        }
                    }
                }
            }
            coverage.entry(name.to_string()).or_default()[good as usize] += 1;
            for c in w.containers.values() {
                match c.ask {
                    Some(Ask { phase: Phase::Closed, .. }) => {
                        coverage.entry("~closed wait".into()).or_default()[1] += 1
                    }
                    Some(Ask { phase: Phase::Taken(_), scope: None, .. }) => {
                        coverage.entry("~taken, expired".into()).or_default()[1] += 1
                    }
                    _ => {}
                }
            }
            same(&l, &w, &ids, &format!("round {round} step {step} {name} ok={good}"));
            // Some closed waits persist across steps.
            let cl: Vec<Key> = w
                .containers
                .iter()
                .filter(|x| x.1.ask.is_some_and(|a| a.phase == Phase::Closed))
                .map(|x| *x.0)
                .collect();
            for k in cl {
                if r(2) == 0 {
                    w.containers.get_mut(&k).unwrap().ask = None;
                    l.stop_waiting(w.containers[&k].place);
                }
            }
        }
    }
    // These are coverage floors, not golden totals. A generator change
    // must still exercise both outcomes and leave real work in flight.
    for (case, min) in [
        ("loan offered", [500, 150]),
        ("loan received", [0, 100]),
        ("line offered in reply", [500, 500]),
        ("answer For via For", [10, 20]),
        ("answer For via Pending", [100, 0]),
        ("answer For via Shared", [50, 0]),
        ("answer Pending via For", [5, 2]),
        ("ask_for", [500, 500]),
        ("hand Pending", [50, 50]),
        ("start_with", [500, 300]),
        ("cancel", [200, 150]),
        ("take", [2, 1000]),
        ("dropped", [500, 500]),
        ("queued at exit", [200, 200]),
        ("taken at exit", [200, 200]),
        ("two roots", [0, 100]),
        ("uncollected", [0, 500]),
        ("~closed wait", [0, 300]),
        ("~taken, expired", [0, 50]),
        ("~family full", [100, 0]),
    ] {
        let counts = coverage.get(case).copied().unwrap_or_default();
        eprintln!("{case}: {counts:?}");
        assert!(counts[0] >= min[0] && counts[1] >= min[1], "{case} {counts:?} below {min:?}");
    }
}
