//! Pin the bytes independently of the encoder. Check every message boundary,
//! including values which are well formed only on one side of desk.
use finish::*;
use std::fmt::Debug;

fn wire<T: Copy + Debug + Eq>(
    value: T,
    size: usize,
    tag: u8,
    encode: fn(T, &mut [u8]) -> Result<(), Error>,
    decode: fn(&[u8]) -> Result<T, Error>,
) -> Vec<u8> {
    let mut bytes = vec![0xcc; size];
    encode(value, &mut bytes).unwrap();
    assert_eq!(bytes[0], tag);
    assert_eq!(decode(&bytes), Ok(value));
    for len in (0..size).chain([size + 1]) {
        let mut other = bytes.clone();
        other.resize(len, 0);
        assert_eq!(decode(&other), Err(Error::Invalid), "tag {tag} length {len}");
        let original = other.clone();
        assert_eq!(encode(value, &mut other), Err(Error::Invalid));
        assert_eq!(other, original);
    }
    for bad in 0..=255 {
        let mut wrong = bytes.clone();
        wrong[0] = bad;
        if bad != tag {
            assert_eq!(decode(&wrong), Err(Error::Invalid), "type {bad}");
        }
    }
    for at in [1, 9] {
        bad_word(&bytes, at, 0, decode);
    }
    bytes
}

fn bad_word<T: Debug + Eq>(bytes: &[u8], at: usize, value: u64, decode: fn(&[u8]) -> Result<T, Error>) {
    let mut wrong = bytes.to_vec();
    wrong[at..at + 8].copy_from_slice(&value.to_le_bytes());
    assert_eq!(decode(&wrong), Err(Error::Invalid), "offset {at} value {value}");
}

fn save() -> Save {
    Save { owner: 13, grant: 19, file: 23, base: 29, edits: u64::MAX, bytes: 0 }
}

fn pending() -> (Desk, Storage, Order) {
    let mut desk = Desk::new(7).unwrap();
    let storage = Storage::new(7).unwrap();
    desk.begin(save(), 29, true).unwrap();
    let draft = desk.begin(save(), 29, true).unwrap();
    desk.take(13, draft, 19, u64::MAX).unwrap();
    let order = desk.forward().unwrap();
    (desk, storage, order)
}

#[test]
fn keys_orders_and_recovery_are_distinct_checked_messages() {
    let (mut d, mut s, o) = pending();
    let draft = wire(o.draft(), Draft::SIZE, 0x11, Draft::encode, Draft::decode);
    let ticket = wire(o.ticket(), Ticket::SIZE, 0x12, Ticket::encode, Ticket::decode);
    assert_eq!(&draft[9..], &2u64.to_le_bytes());
    assert_eq!(&ticket[9..], &1u64.to_le_bytes());
    let order = wire(o, Order::SIZE, 0x13, Order::encode, Order::decode);
    let mut expected = vec![0x13];
    for n in [7, 1, 13, 19, 23, 29, u64::MAX, 0, 2] {
        expected.extend(n.to_le_bytes());
    }
    assert_eq!(order, expected);
    for at in [17, 25, 33, 41, 65] {
        bad_word(&order, at, 0, Order::decode);
    }
    for n in [MAX_BYTES as u64 + 1, u64::MAX] {
        bad_word(&order, 57, n, Order::decode);
    }
    let mut largest = order;
    largest[57..65].copy_from_slice(&(MAX_BYTES as u64).to_le_bytes());
    assert_eq!(Order::decode(&largest).unwrap().save().bytes, MAX_BYTES);

    d.end();
    s.end(false);
    d.expect(9).unwrap();
    s.barrier(9).unwrap();
    let recovery = s.recovered(9).unwrap();
    let bytes = wire(recovery, Recovery::SIZE, 0x15, Recovery::encode, Recovery::decode);
    for n in [6, 7] {
        bad_word(&bytes, 9, n, Recovery::decode);
    }
    d.reconnect(Recovery::decode(&bytes).unwrap()).unwrap();
}

fn result_tags<T: Debug + Eq>(bytes: &[u8], at: usize, last: u8, decode: fn(&[u8]) -> Result<T, Error>) {
    for tag in 0..=255 {
        for rev in [0u64, 1, u64::MAX] {
            let mut other = bytes.to_vec();
            other[at] = tag;
            other[at + 1..].copy_from_slice(&rev.to_le_bytes());
            let valid = (tag == 1 && rev != 0) || ((2..=last).contains(&tag) && rev == 0);
            assert_eq!(decode(&other).is_ok(), valid, "tag {tag}, rev {rev}");
        }
    }
}

fn report(r: Report, tag: u8) {
    let b = wire(r, Report::SIZE, 0x16, Report::encode, Report::decode);
    assert_eq!(b[65], tag);
    for at in [17, 25, 33, 41] {
        bad_word(&b, at, 0, Report::decode);
    }
    bad_word(&b, 57, MAX_BYTES as u64 + 1, Report::decode);
    result_tags(&b, 65, 8, Report::decode);
}

#[test]
fn only_storage_outcomes_can_cross_as_answers() {
    for tag in 1..=4 {
        let (mut d, mut s, o) = pending();
        let a = match tag {
            1 => {
                s.accept(o, 29).unwrap();
                s.publish(o.ticket()).unwrap();
                s.confirm(o.ticket(), u64::MAX).unwrap()
            }
            2 => s.probe(o.ticket()).unwrap(),
            3 => s.accept(o, 30).unwrap().unwrap(),
            _ => {
                s.accept(o, 29).unwrap();
                s.refuse(o.ticket()).unwrap()
            }
        };
        let b = wire(a, Answer::SIZE, 0x14, Answer::encode, Answer::decode);
        assert_eq!(b[17], tag);
        result_tags(&b, 17, 4, Answer::decode);
        let r = d.receive(Answer::decode(&b).unwrap()).unwrap();
        report(r, tag);
        report(r.without_attribution(), 8);
    }
    let (mut d, _, o) = pending();
    report(d.status(13, o.draft()).unwrap(), 6);
    d.doubt();
    report(d.status(13, o.draft()).unwrap(), 7);
    let mut d = Desk::new(10).unwrap();
    let id = d.begin(save(), 29, true).unwrap();
    report(d.cancel(13, id).unwrap(), 5);
}

#[test]
fn status_checks_owner_number_and_stream_even_during_recovery() {
    let (mut d, _, o) = pending();
    let mut b = [0; Draft::SIZE];
    o.draft().encode(&mut b).unwrap();
    for _ in 0..2 {
        assert!(d.status(13, o.draft()).is_some());
        assert_eq!(d.status(14, o.draft()), None);
        for at in [1, 9] {
            let mut wrong = b;
            wrong[at] ^= 1;
            assert_eq!(d.status(13, Draft::decode(&wrong).unwrap()), None);
        }
        d.end();
    }
}

#[test]
fn replacement_starts_closed_and_preserves_the_kernel_mark() {
    assert!(Desk::replacement(0, false).is_err());
    assert!(Storage::replacement(0, Mark::Clean).is_err());
    let (mut d, mut s, o) = pending();
    s.accept(o, 29).unwrap();
    s.publish(o.ticket()).unwrap();
    let a = s.confirm(o.ticket(), 30).unwrap();
    d.receive(a).unwrap();
    for mark in [Mark::Clean, Mark::Outstanding, Mark::Doubt] {
        let doubt = mark == Mark::Doubt;
        let mut s = Storage::replacement(7, mark).unwrap();
        let mut d = Desk::replacement(7, doubt).unwrap();
        assert_eq!(d.gate(), if doubt { Gate::Doubt } else { Gate::Recovering });
        assert_eq!(s.stage(), if doubt { Stage::Doubt } else { Stage::Restart });
        assert!(s.probe(o.ticket()).is_err());
        assert!(d.receive(a).is_err());
        assert!(d.begin(save(), 29, true).is_err());
        assert!(d.settled(13, o.draft(), save()).is_err());
        s.end(true);
        assert_eq!(s.stage(), if mark == Mark::Clean { Stage::Restart } else { Stage::Doubt });
    }
}

#[test]
fn replacement_after_interrupted_barrier_and_settled_report() {
    for both in [false, true] {
        let (mut d, mut s, o) = pending();
        let id = o.draft();
        assert_eq!(d.settled(13, id, save()), Err(Error::Busy));
        d.end();
        s.end(false);
        d.expect(9).unwrap();
        s.barrier(9).unwrap();
        d.end();
        if both {
            d = Desk::replacement(9, false).unwrap();
        }
        s = Storage::replacement(9, Mark::Outstanding).unwrap();
        assert!(d.expect(9).is_err());
        assert!(s.barrier(9).is_err());
        assert!(d.settled(13, id, save()).is_err());
        d.expect(10).unwrap();
        s.barrier(10).unwrap();
        assert!(d.settled(13, id, save()).is_err());
        let from_recovery = d.reconnect(s.recovered(10).unwrap()).unwrap();
        let r = d.settled(13, id, save()).unwrap();
        if both {
            assert_eq!(from_recovery, None);
        } else {
            assert_eq!(from_recovery, Some(r));
        }
        assert_eq!(d.settled(14, id, save()), Err(Error::NoRight));
        assert_eq!(d.settled(13, id, Save { file: 0, ..save() }), Err(Error::Invalid));
        let target = |revision, equal| Target::Verified { draft: id, file: 23, revision, equal };
        assert_eq!(r.row(false, Target::Unknown), Row::Doubt);
        assert_eq!(r.row(false, target(30, true)), Row::OnDisk(30));
        assert_eq!(r.row(false, target(29, false)), Row::Earlier);
        assert_eq!(r.row(false, target(30, false)), Row::Changed);
        assert_eq!(r.row(false, Target::Deleted { draft: id, file: 23 }), Row::Deleted);
        let current = d.begin(save(), 29, true).unwrap();
        assert_eq!(d.settled(13, current, save()), Err(Error::Stale));
        let future = Desk::new(11).unwrap().begin(save(), 29, true).unwrap();
        assert_eq!(d.settled(13, future, save()), Err(Error::Stale));
        d.doubt();
        assert_eq!(d.settled(13, id, save()), Err(Error::Blocked));
    }
}

#[test]
fn delayed_finish_after_restart_cannot_authorize_another_save() {
    let mut d = Desk::new(7).unwrap();
    let old = d.begin(save(), 29, true).unwrap();
    d.end();
    let mut s = Storage::replacement(7, Mark::Clean).unwrap();
    d.expect(8).unwrap();
    s.barrier(8).unwrap();
    assert_eq!(d.reconnect(s.recovered(8).unwrap()), Ok(None));
    let new = d.begin(save(), 29, true).unwrap();
    assert_eq!(old.number(), new.number());
    assert_eq!(d.take(13, old, 19, u64::MAX), Err(Error::Stale));
    assert_eq!(d.progress(13, new), Ok(0));
    let report = d.settled(13, old, save()).unwrap();
    let earlier = Target::Verified { draft: old, file: 23, revision: 29, equal: false };
    assert_eq!(report.row(false, earlier), Row::Earlier);
    assert_eq!(report.row(false, Target::Unknown), Row::Doubt);
}
