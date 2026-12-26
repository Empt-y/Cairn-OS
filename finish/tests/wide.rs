//! Three owners and two files. Vary piece sizes, replay orders and answers,
//! delay service loss notifications and interrupt recovery.
use finish::*;
use std::collections::HashMap;
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fate {
    Open,
    Done(u64),
    Never,
}
#[test]
fn wide_world() {
    let mut x = 0xdead_beef_1234_5677u64;
    let mut n = move |m: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        ((x >> 20) % m as u64) as usize
    };
    // Replacement, publication, confirmation, probe, delivery, lost recovery,
    // recovery, doubt, uncertain result and healthy restart.
    let mut counts = [0usize; 10];
    for _ in 0..60_000 {
        let (mut desk, mut storage) = (Desk::new(1).unwrap(), Storage::new(1).unwrap());
        let mut rev = [1u64, 1];
        let mut next = 1u64;
        let mut birth = 1u64;
        let mut fate: HashMap<(u64, u64), Fate> = HashMap::new();
        let mut open: HashMap<u64, (Draft, Save, usize)> = HashMap::new();
        let (mut orders, mut answers): (Vec<Order>, Vec<Answer>) = (vec![], vec![]);
        let mut active = None;
        let mut edits = 0;
        let (mut end_pending, mut doubt_pending) = (false, false);
        let key = |q: Draft| (q.stream(), q.number());
        for _ in 0..150 {
            let owner = 1 + n(3) as u64;
            let mut told: Option<Report> = None;
            match n(24) {
                0..=2 => {
                    let file = n(2);
                    edits += 1;
                    let snapshot = Save {
                        owner,
                        grant: owner,
                        file: 1 + file as u64,
                        base: rev[file],
                        edits,
                        bytes: n(4),
                    };
                    if let Ok(id) = desk.begin(snapshot, rev[file], true) {
                        if open.contains_key(&owner) {
                            counts[0] += 1;
                        }
                        open.insert(owner, (id, snapshot, 0));
                    }
                }
                3..=6 => {
                    if let Some(e) = open.get_mut(&owner) {
                        let left = e.1.bytes - e.2;
                        if left > 0 {
                            let k = 1 + n(left);
                            if desk.send(owner, e.0, e.2, k).is_ok() {
                                e.2 += k;
                            }
                        }
                    }
                }
                7..=9 => {
                    if let Some(&(id, snapshot, got)) = open.get(&owner) {
                        let r = desk.take(owner, id, owner, snapshot.edits);
                        if r.is_ok() {
                            assert_eq!(got, snapshot.bytes);
                            open.remove(&owner);
                            assert!(active.replace((owner, id)).is_none());
                            fate.insert(key(id), Fate::Open);
                        }
                    }
                }
                10 | 11 => {
                    if let Ok(o) = desk.forward() {
                        orders.push(o);
                    }
                }
                12..=14 => {
                    if !orders.is_empty() {
                        let o = orders[orders.len() - 1 - if n(4) == 0 { n(orders.len()) } else { 0 }];
                        let file = o.save().file as usize - 1;
                        match storage.accept(o, rev[file]) {
                            Ok(Some(a)) => answers.push(a),
                            Ok(None) => {
                                assert_eq!(rev[file], o.save().base);
                                assert_eq!(
                                    fate[&key(o.draft())],
                                    Fate::Open,
                                    "began twice or after settlement"
                                );
                            }
                            _ => {}
                        }
                    }
                }
                15 => {
                    if let Some(o) = orders.last() {
                        if storage.publish(o.ticket()).is_ok() {
                            counts[1] += 1;
                        }
                    }
                }
                16 | 17 => {
                    if let Some(o) = orders.last() {
                        if storage.stage() == Stage::Publishing {
                            let file = o.save().file as usize - 1;
                            next += 1;
                            let a = storage.confirm(o.ticket(), next).unwrap();
                            assert_eq!(fate.insert(key(o.draft()), Fate::Done(next)), Some(Fate::Open));
                            rev[file] = next;
                            answers.push(a);
                            counts[2] += 1;
                        } else if n(3) == 0 {
                            if let Ok(a) = storage.refuse(o.ticket()) {
                                answers.push(a);
                            }
                        }
                    }
                }
                18 => {
                    if !orders.is_empty() {
                        let o = orders[orders.len() - 1 - if n(3) == 0 { n(orders.len()) } else { 0 }];
                        if let Ok(a) = storage.probe(o.ticket()) {
                            answers.push(a);
                            counts[3] += 1;
                        }
                    }
                }
                19 | 20 => {
                    if !answers.is_empty() {
                        let a = answers[answers.len() - 1 - if n(3) == 0 { n(answers.len()) } else { 0 }];
                        if let Ok(r) = desk.receive(a) {
                            told = Some(r);
                            counts[4] += 1;
                        }
                    }
                }
                21 => {
                    if n(4) == 0 && !end_pending {
                        let lost = n(6) == 0;
                        if storage.stage() == Stage::Publishing && !lost && n(2) == 0 {
                            let o = orders.last().unwrap();
                            let file = o.save().file as usize - 1;
                            next += 1;
                            rev[file] = next;
                            fate.insert(key(o.draft()), Fate::Done(next));
                        }
                        if n(2) == 0 {
                            desk.end();
                            storage.end(lost);
                            open.clear();
                        } else {
                            storage.end(lost);
                            end_pending = true;
                        }
                        if storage.stage() == Stage::Doubt {
                            doubt_pending = true;
                        }
                    }
                }
                22 => {
                    if end_pending {
                        desk.end();
                        open.clear();
                        end_pending = false;
                    } else if doubt_pending {
                        desk.doubt();
                        open.clear();
                        doubt_pending = false;
                    } else if desk.gate() == Gate::Recovering && storage.stage() == Stage::Restart {
                        birth += 1;
                        desk.expect(birth).unwrap();
                        storage.barrier(birth).unwrap();
                    }
                }
                _ => {
                    if storage.stage() == Stage::Barrier && !end_pending && n(3) > 0 {
                        let p = storage.recovered(birth).unwrap();
                        if n(3) == 0 {
                            storage.end(false);
                            desk.end();
                            counts[5] += 1;
                        } else {
                            told = desk.reconnect(p).unwrap();
                            assert_eq!(active.is_some(), told.is_some());
                            counts[6] += 1;
                            assert_eq!(desk.gate(), Gate::Ready);
                            if let Some(r) = told {
                                assert_eq!(r.row(false, Target::Unknown), Row::Doubt);
                            }
                        }
                    } else if n(60) == 0 {
                        storage.doubt();
                        doubt_pending = true;
                        counts[7] += 1;
                    }
                }
            }
            if let Some(r) = told {
                assert_eq!(active.take(), Some((r.save().owner, r.draft())));
                let k = key(r.draft());
                let file = r.save().file as usize - 1;
                let was = fate[&k];
                match r.row(false, Target::Unknown) {
                    Row::Saved(v) => assert_eq!(was, Fate::Done(v)),
                    Row::NotSaved(_) => assert_eq!(was, Fate::Open),
                    Row::Doubt => counts[8] += 1,
                    z => panic!("{z:?}"),
                }
                let eq = was == Fate::Done(rev[file]);
                let row = r.without_attribution().row(
                    false,
                    Target::Verified {
                        draft: r.draft(),
                        file: r.save().file,
                        revision: rev[file],
                        equal: eq,
                    },
                );
                let want = if eq {
                    Row::OnDisk(rev[file])
                } else if rev[file] == r.save().base {
                    Row::Earlier
                } else {
                    Row::Changed
                };
                assert_eq!(row, want);
                if was == Fate::Open {
                    fate.insert(k, Fate::Never);
                }
            }
            let held: usize = open.values().map(|e| e.1.bytes).sum::<usize>()
                + active.map_or(0, |(owner, draft)| desk.status(owner, draft).unwrap().save().bytes);
            assert_eq!(desk.reserved(), held);
            for (owner, e) in &open {
                assert_eq!(desk.progress(*owner, e.0), Ok(e.2));
            }
        }
        // Liveness: outside doubt a fresh recovery always reopens the disk.
        if end_pending {
            desk.end();
        }
        if doubt_pending {
            desk.doubt();
        }
        if storage.stage() != Stage::Doubt {
            desk.end();
            storage.end(false);
            birth += 1;
            desk.expect(birth).unwrap();
            storage.barrier(birth).unwrap();
            desk.reconnect(storage.recovered(birth).unwrap()).unwrap();
            assert_eq!((desk.gate(), storage.stage()), (Gate::Ready, Stage::Ready));
            counts[9] += 1;
        }
    }
    println!("WIDE {counts:?}");
    assert!(counts.iter().all(|&v| v > 50));
}
