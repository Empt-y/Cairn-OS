//! What the review of the replacements and the messages found untested.
use finish::*;

fn save(edits: u64) -> Save {
    Save { owner: 13, grant: 19, file: 23, base: 29, edits, bytes: 0 }
}

fn sent(d: &mut Desk, edits: u64) -> Order {
    d.begin(save(edits), 29, true).unwrap();
    let draft = d.begin(save(edits), 29, true).unwrap();
    d.take(13, draft, 19, edits).unwrap();
    d.forward().unwrap()
}

fn words(first: u8, numbers: &[u64]) -> Vec<u8> {
    [first].into_iter().chain(numbers.iter().flat_map(|n| n.to_le_bytes())).collect()
}

/// Both sides could swap two numbers and still understand each other.
#[test]
fn answers_and_reports_have_fixed_bytes_also_for_an_untouched_text() {
    let (mut d, mut s) = (Desk::new(7).unwrap(), Storage::new(7).unwrap());
    let o = sent(&mut d, 0);
    let mut b = [0; Order::SIZE];
    o.encode(&mut b).unwrap();
    assert_eq!(Order::decode(&b), Ok(o));
    s.accept(o, 29).unwrap();
    s.publish(o.ticket()).unwrap();
    let a = s.confirm(o.ticket(), 31).unwrap();
    let mut b = [0; Answer::SIZE];
    a.encode(&mut b).unwrap();
    assert_eq!(b[..], [words(0x14, &[7, 1]), words(1, &[31])].concat());
    assert_eq!(Answer::decode(&b), Ok(a));
    let r = d.receive(a).unwrap();
    let mut b = [0; Report::SIZE];
    r.encode(&mut b).unwrap();
    assert_eq!(b[..], [words(0x16, &[7, 2, 13, 19, 23, 29, 0, 0]), words(1, &[31])].concat());
    assert_eq!(Report::decode(&b), Ok(r));
}

#[test]
fn an_older_save_is_settled_only_while_nothing_runs() {
    let old = sent(&mut Desk::new(7).unwrap(), 5).draft();
    let mut d = Desk::replacement(7, false).unwrap();
    let mut s = Storage::replacement(7, Mark::Clean).unwrap();
    assert_eq!(d.settled(13, old, save(5)), Err(Error::Blocked));
    d.expect(u64::MAX).unwrap();
    s.barrier(u64::MAX).unwrap();
    let mut b = [0; Recovery::SIZE];
    s.recovered(u64::MAX).unwrap().encode(&mut b).unwrap();
    d.reconnect(Recovery::decode(&b).unwrap()).unwrap();
    assert!(d.settled(13, old, save(5)).is_ok());
    for bad in [
        Save { grant: 0, ..save(5) },
        Save { file: 0, ..save(5) },
        Save { base: 0, ..save(5) },
        Save { bytes: MAX_BYTES + 1, ..save(5) },
    ] {
        assert_eq!(d.settled(13, old, bad), Err(Error::Invalid));
    }
    let draft = d.begin(save(6), 29, true).unwrap();
    d.take(13, draft, 19, 6).unwrap();
    assert_eq!(d.settled(13, old, save(5)), Err(Error::Busy));
    d.forward().unwrap();
    assert_eq!(d.settled(13, old, save(5)), Err(Error::Busy));
}

#[test]
fn work_under_way_and_doubt_never_become_settled() {
    let mut d = Desk::new(7).unwrap();
    let o = sent(&mut d, 5);
    let same = Target::Verified { draft: o.draft(), file: 23, revision: 29, equal: false };
    let pending = d.status(13, o.draft()).unwrap();
    assert_eq!(pending.without_attribution(), pending);
    assert_eq!(pending.without_attribution().row(false, same), Row::Pending);
    d.doubt();
    let doubt = d.status(13, o.draft()).unwrap();
    assert_eq!(doubt.without_attribution(), doubt);
    assert_eq!(doubt.without_attribution().row(false, same), Row::Doubt);
}

#[test]
fn a_recovery_that_arrives_after_doubt_opens_nothing() {
    let (mut d, mut s) = (Desk::new(7).unwrap(), Storage::new(7).unwrap());
    d.end();
    s.end(false);
    d.expect(8).unwrap();
    s.barrier(8).unwrap();
    let proof = s.recovered(8).unwrap();
    d.doubt();
    assert_eq!(d.reconnect(proof), Err(Error::Blocked));
    assert_eq!(d.expect(9), Err(Error::Blocked));
    assert_eq!(d.gate(), Gate::Doubt);
}

/// The driver can die while desk and storage live on. They count from the start again.
#[test]
fn the_same_two_go_on_after_a_recovery() {
    let (mut d, mut s) = (Desk::new(7).unwrap(), Storage::new(7).unwrap());
    for birth in 8..12 {
        for revision in [31, 37] {
            let o = sent(&mut d, 5);
            assert_eq!(s.accept(o, 29), Ok(None));
            s.publish(o.ticket()).unwrap();
            let report = d.receive(s.confirm(o.ticket(), revision).unwrap()).unwrap();
            assert_eq!(report.row(false, Target::Unknown), Row::Saved(revision));
        }
        d.end();
        s.end(true);
        assert_eq!(s.stage(), Stage::Restart);
        d.expect(birth).unwrap();
        s.barrier(birth).unwrap();
        d.reconnect(s.recovered(birth).unwrap()).unwrap();
    }
}

/// Storage misses a piece. It says so before it accepts, and nothing is written.
#[test]
fn missing_bytes_mean_that_nothing_began() {
    let (mut d, mut s) = (Desk::new(7).unwrap(), Storage::new(7).unwrap());
    let o = sent(&mut d, 5);
    let report = d.receive(s.probe(o.ticket()).unwrap()).unwrap();
    assert_eq!(report.row(false, Target::Unknown), Row::NotSaved(Reason::NeverBegan));
    assert_eq!((s.stage(), s.outstanding(), d.gate()), (Stage::Ready, false, Gate::Ready));
    assert!(s.accept(o, 29).is_err());
}
