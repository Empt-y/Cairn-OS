//! G1 decides what may be said. G2 must authenticate the grant and the
//! stream, actually stop the services, preserve text and prompt before exit.
//! Real byte comparison, writes, power loss and reset/flush facts are external.
use finish::*;

fn save(owner: u64) -> Save {
    Save { owner, grant: owner + 10, base: 5, file: 9, edits: 31, bytes: 2 }
}

fn draft(d: &mut Desk, owner: u64) -> Draft {
    let id = d.begin(save(owner), 5, true).unwrap();
    d.send(owner, id, 0, 1).unwrap();
    d.send(owner, id, 1, 1).unwrap();
    id
}

fn dispatch(d: &mut Desk, owner: u64, id: Draft) -> Order {
    d.take(owner, id, save(owner).grant, 31).unwrap();
    d.forward().unwrap()
}

fn ordered() -> (Desk, Storage, Order) {
    let mut d = Desk::new(1).unwrap();
    let id = draft(&mut d, 1);
    let order = dispatch(&mut d, 1, id);
    (d, Storage::new(1).unwrap(), order)
}

fn commit(s: &mut Storage, o: Order) -> Answer {
    assert_eq!(s.accept(o, 5), Ok(None));
    s.publish(o.ticket()).unwrap();
    s.confirm(o.ticket(), 6).unwrap()
}

fn target(draft: Draft, revision: u64, equal: bool) -> Target {
    Target::Verified { draft, file: 9, revision, equal }
}

#[test]
fn t07_exit_on_either_side_of_take() {
    let mut d = Desk::new(1).unwrap();
    let a = draft(&mut d, 1);
    d.exit(1);
    assert_eq!(d.take(1, a, 11, 31), Err(Error::Stale));
    assert!(d.forward().is_err());
    assert_eq!(d.reserved(), 0);
    let b = draft(&mut d, 2);
    d.take(2, b, 12, 31).unwrap();
    d.exit(2);
    assert_eq!(d.reserved(), 2);
    assert_eq!(d.forward().unwrap().draft(), b);
}

#[test]
fn t08_one_winner_and_no_mixed_read() {
    let mut d = Desk::new(1).unwrap();
    let mut s = Storage::new(1).unwrap();
    let a = draft(&mut d, 1);
    let b = draft(&mut d, 2);
    let first = dispatch(&mut d, 2, b);
    let ok = commit(&mut s, first);
    assert_eq!(d.receive(ok).unwrap().row(false, Target::Unknown), Row::Saved(6));
    let second = dispatch(&mut d, 1, a);
    let no = s.accept(second, 6).unwrap().unwrap();
    assert!(s.publish(second.ticket()).is_err());
    assert_eq!(d.receive(no).unwrap().row(false, Target::Unknown), Row::NotSaved(Reason::Changed));
    assert!(s.probe(first.ticket()).is_err());
    let mut read = Read::new(5, 2).unwrap();
    read.piece(5, 0, 1).unwrap();
    assert_eq!(read.piece(6, 1, 1), Err(Error::Changed));
    assert!(read.piece(5, 1, 1).is_err());
    assert!(!read.complete());
    let mut good = Read::new(6, 2).unwrap();
    good.piece(6, 0, 2).unwrap();
    assert!(good.complete());
}

#[test]
fn t09_first_matching_row_and_lost_answers() {
    let (mut d, mut s, o) = ordered();
    let id = o.draft();
    let pending = d.status(1, id).unwrap();
    let same = target(id, 5, true);
    assert_eq!(pending.row(false, same), Row::Pending);
    assert_eq!(pending.row(true, same), Row::Doubt);
    let answer = commit(&mut s, o);
    // Lost to desk. Storage remembers exactly the latest result.
    assert_eq!(s.probe(o.ticket()), Ok(answer));
    let saved = d.receive(s.probe(o.ticket()).unwrap()).unwrap();
    assert_eq!(saved.row(true, Target::Unknown), Row::Saved(6));
    let over = saved.without_attribution();
    assert_eq!(over.row(true, same), Row::Doubt);
    assert_eq!(over.row(false, Target::Unknown), Row::Doubt);
    assert_eq!(over.row(false, target(id, 6, true)), Row::OnDisk(6));
    assert_eq!(over.row(false, target(id, 8, false)), Row::Changed);
    assert_eq!(over.row(false, Target::Deleted { draft: id, file: 9 }), Row::Deleted);
    assert_eq!(over.row(false, Target::Deleted { draft: id, file: 10 }), Row::Doubt);

    let (mut d, mut s, o) = ordered();
    let never = s.probe(o.ticket()).unwrap();
    assert_eq!(s.accept(o, 5), Err(Error::Stale));
    assert_eq!(s.probe(o.ticket()), Ok(never));
    let refused = d.receive(never).unwrap();
    assert_eq!(refused.row(true, same), Row::NotSaved(Reason::NeverBegan));
    let over = refused.without_attribution();
    assert_eq!(over.row(false, target(o.draft(), 5, false)), Row::Earlier);
    // Identical bytes win over an unchanged revision.
    assert_eq!(over.row(false, target(o.draft(), 5, true)), Row::OnDisk(5));
    let newer = draft(&mut d, 2);
    assert_eq!(over.row(false, target(newer, 5, true)), Row::Doubt);
    assert_eq!(over.row(false, target(o.draft(), 0, true)), Row::Doubt);
}

#[test]
fn t18_cancel_before_during_and_after_finish() {
    // A key is not consent. G2 must ask before discarding editor text.
    let mut d = Desk::new(1).unwrap();
    let id = draft(&mut d, 1);
    assert_eq!(d.cancel(1, id).unwrap().row(false, Target::Unknown), Row::NotSaved(Reason::NotTaken));
    assert!(d.take(1, id, 11, 31).is_err());
    let (mut d, mut s, o) = ordered();
    assert_eq!(d.cancel(1, o.draft()), Err(Error::Stale));
    let report = d.receive(commit(&mut s, o)).unwrap();
    assert_eq!(d.cancel(1, o.draft()), Err(Error::Stale));
    assert_eq!(report.row(false, Target::Unknown), Row::Saved(6));
}

#[test]
fn t21_accepted_work_outlives_owner_exactly_once() {
    let mut d = Desk::new(1).unwrap();
    let mut s = Storage::new(1).unwrap();
    let a = draft(&mut d, 1);
    d.take(1, a, 11, 31).unwrap();
    d.exit(1);
    d.abandon(1, 11);
    assert!(d.send(1, a, 0, 1).is_err());
    let o = d.forward().unwrap();
    assert_eq!(o.save(), save(1));
    assert!(d.forward().is_err());
    let answer = commit(&mut s, o);
    assert!(s.accept(o, 5).is_err());
    assert_eq!(d.receive(answer).unwrap().draft(), a);
    assert_eq!(d.receive(answer), Err(Error::Stale));
    assert_eq!(d.reserved(), 0);
}

#[test]
fn t22_identical_bytes_do_not_identify_a_writer() {
    let mut d = Desk::new(1).unwrap();
    let mut s = Storage::new(1).unwrap();
    let a = draft(&mut d, 1);
    let b = draft(&mut d, 2);
    let first = dispatch(&mut d, 1, a);
    let lost = d.receive(commit(&mut s, first)).unwrap().without_attribution();
    let second = dispatch(&mut d, 2, b);
    let refused = d.receive(s.accept(second, 6).unwrap().unwrap()).unwrap();
    let seen = target(b, 6, true);
    assert_eq!(lost.row(false, target(a, 6, true)), Row::OnDisk(6));
    assert_eq!(refused.row(false, seen), Row::NotSaved(Reason::Changed));
    assert_eq!(refused.without_attribution().row(false, seen), Row::OnDisk(6));
}

#[test]
fn t23_saved_applies_only_to_the_frozen_edit_stamp() {
    let (mut d, mut s, o) = ordered();
    let report = d.receive(commit(&mut s, o)).unwrap();
    assert!(!report.dirty(31, false, Target::Unknown));
    assert!(report.dirty(32, false, Target::Unknown));
    assert!(report.without_attribution().dirty(32, false, target(o.draft(), 6, true)));
}

#[test]
fn t24_driver_loss_and_t33_interrupted_startup_flush_latch_doubt() {
    for startup in [false, true] {
        let (mut d, mut s, o) = ordered();
        if startup {
            d.end();
            s.end(false);
            d.expect(2).unwrap();
            s.barrier(2).unwrap();
        } else {
            s.accept(o, 5).unwrap();
            s.publish(o.ticket()).unwrap();
            assert!(s.refuse(o.ticket()).is_err());
        }
        assert!(s.outstanding());
        s.end(true);
        d.doubt();
        s.end(false);
        d.end();
        assert_eq!(s.stage(), Stage::Doubt);
        assert_eq!(d.gate(), Gate::Doubt);
        assert!(s.accept(o, 5).is_err());
        assert!(s.publish(o.ticket()).is_err());
        assert!(s.confirm(o.ticket(), 6).is_err());
        assert!(s.barrier(3).is_err());
        assert!(s.recovered(2).is_err());
        assert_eq!(d.status(1, o.draft()).unwrap().row(false, Target::Unknown), Row::Doubt);
    }
}

#[test]
fn t32_status_and_stale_messages_cannot_unlock_the_disk() {
    let mut d = Desk::new(1).unwrap();
    let mut s = Storage::new(1).unwrap();
    let a = draft(&mut d, 1);
    let b = draft(&mut d, 2);
    let c = d.begin(save(3), 5, true).unwrap();
    let first = dispatch(&mut d, 1, a);
    let old = s.probe(first.ticket()).unwrap();
    d.receive(old).unwrap();
    let second = dispatch(&mut d, 2, b);
    s.accept(second, 5).unwrap();
    s.publish(second.ticket()).unwrap();
    assert_eq!(d.receive(old), Err(Error::Stale));
    assert!(s.probe(second.ticket()).is_err());
    assert_eq!(d.status(2, b).unwrap().row(false, target(b, 5, false)), Row::Pending);
    assert_eq!(d.send(3, c, 0, 1), Err(Error::Busy));
    assert_eq!(d.take(3, c, 13, 31), Err(Error::Busy));
    let late = s.confirm(second.ticket(), 6).unwrap();
    d.end();
    s.end(false);
    assert_eq!(d.receive(late), Err(Error::Stale));
    assert_eq!(d.gate(), Gate::Recovering);
    d.expect(2).unwrap();
    s.barrier(2).unwrap();
    let delayed = s.recovered(2).unwrap();
    d.end();
    s.end(false);
    d.expect(3).unwrap();
    s.barrier(3).unwrap();
    assert_eq!(d.reconnect(delayed), Err(Error::Stale));
    let settled = d.reconnect(s.recovered(3).unwrap()).unwrap().unwrap();
    assert_eq!(settled.row(false, target(b, 6, true)), Row::OnDisk(6));
    let new = draft(&mut d, 1);
    let third = dispatch(&mut d, 1, new);
    assert_eq!(third.ticket().serial(), old.ticket().serial());
    assert_eq!(d.receive(old), Err(Error::Stale));
    assert_eq!(s.accept(first, 5), Err(Error::Stale));
    assert_eq!(d.gate(), Gate::Sent);
}

#[test]
fn exact_limits_and_all_four_reclamation_paths() {
    use core::mem::size_of;
    eprintln!(
        "Desk {} Storage {} Order {} Answer {} Report {}",
        size_of::<Desk>(),
        size_of::<Storage>(),
        size_of::<Order>(),
        size_of::<Answer>(),
        size_of::<Report>()
    );
    assert!(size_of::<Desk>() <= 1536 && size_of::<Storage>() <= 192);
    let mut d = Desk::new(7).unwrap();
    let big = |owner| Save { bytes: MAX_BYTES, ..save(owner) };
    for owner in 1..=4 {
        d.begin(big(owner), 5, true).unwrap();
    }
    assert_eq!(d.reserved(), RESERVED);
    assert_eq!(d.begin(save(5), 5, true), Err(Error::Full));
    let id = d.begin(big(4), 5, true).unwrap();
    let mut at = 0;
    while at < MAX_BYTES {
        let n = (MAX_BYTES - at).min(PIECE);
        d.send(4, id, at, n).unwrap();
        at += n;
    }
    assert_eq!(d.progress(4, id), Ok(MAX_BYTES));
    let next = d.begin(save(4), 5, true).unwrap();
    assert!(d.send(4, id, 0, 1).is_err());
    assert_eq!(d.progress(4, next), Ok(0));
    assert_eq!(d.reserved(), 3 * MAX_BYTES + 2);
    d.exit(1);
    d.abandon(2, 12);
    d.abandon(3, 12);
    assert_eq!(d.reserved(), MAX_BYTES + 2);
    d.end();
    assert_eq!(d.reserved(), 0);
    let mut d = Desk::new(8).unwrap();
    for owner in 1..=DRAFTS as u64 {
        draft(&mut d, owner);
    }
    assert_eq!(d.begin(save(99), 5, true), Err(Error::Full));
    let last = d.begin(Save { bytes: 0, ..save(16) }, 5, true).unwrap();
    d.take(16, last, 26, 31).unwrap();
}

#[test]
fn malformed_pieces_and_rights_do_not_displace_other_work() {
    let mut d = Desk::new(1).unwrap();
    let old = draft(&mut d, 1);
    assert_eq!(d.begin(save(1), 6, true), Err(Error::Changed));
    assert_eq!(d.begin(save(1), 5, false), Err(Error::NoSpace));
    assert_eq!(d.begin(Save { bytes: MAX_BYTES + 1, ..save(1) }, 5, true), Err(Error::Invalid));
    assert_eq!(d.take(1, old, 12, 31), Err(Error::NoRight));
    assert_eq!(d.take(1, old, 11, 32), Err(Error::Changed));
    assert_eq!(d.cancel(2, old), Err(Error::Stale));
    for (offset, n) in [(0, 0), (1, 1), (usize::MAX, 1), (0, usize::MAX), (0, PIECE + 1)] {
        let id = d.begin(Save { bytes: MAX_BYTES, ..save(2) }, 5, true).unwrap();
        assert_eq!(d.take(2, id, 12, 31), Err(Error::Incomplete));
        assert_eq!(d.send(2, id, offset, n), Err(Error::WrongPiece));
        assert_eq!(d.progress(2, id), Err(Error::Stale));
    }
    let id = d.begin(save(2), 5, true).unwrap();
    d.send(2, id, 0, 1).unwrap();
    assert_eq!(d.send(2, id, 1, 2), Err(Error::WrongPiece));
    assert_eq!(d.progress(1, old), Ok(2));
    assert_eq!(d.reserved(), 2);
    let mut r = Read::new(1, 1).unwrap();
    assert_eq!(r.piece(1, 0, usize::MAX), Err(Error::WrongPiece));
    assert!(!r.complete());
}

#[test]
fn drive_doubt_preserves_only_an_already_issued_confirmation() {
    let (mut d, mut s, o) = ordered();
    let a = commit(&mut s, o);
    d.doubt();
    s.doubt();
    assert_eq!(d.receive(a).unwrap().row(true, Target::Unknown), Row::Saved(6));
    assert_eq!(d.gate(), Gate::Doubt);
    assert!(d.begin(save(1), 5, true).is_err());
    let (mut d, mut s, o) = ordered();
    let a = commit(&mut s, o);
    d.doubt();
    d.end();
    assert!(d.receive(a).is_err());
    let (_, mut s, o) = ordered();
    s.accept(o, 5).unwrap();
    s.publish(o.ticket()).unwrap();
    assert!(s.confirm(o.ticket(), 5).is_err());
    assert_eq!(s.stage(), Stage::Doubt);
}
