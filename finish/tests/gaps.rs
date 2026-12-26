use finish::*;

fn snapshot(owner: u64) -> Save {
    Save { owner, grant: owner + 10, base: 5, file: 9, edits: 31, bytes: 0 }
}

fn dispatch(d: &mut Desk, owner: u64) -> Order {
    let id = d.begin(snapshot(owner), 5, true).unwrap();
    d.take(owner, id, owner + 10, 31).unwrap();
    d.forward().unwrap()
}

fn desk(n: u64) -> Desk {
    Desk::new(n).unwrap()
}

fn storage(n: u64) -> Storage {
    Storage::new(n).unwrap()
}

#[test]
fn k01_matches_stream() {
    let (mut a, mut b) = (desk(1), desk(2));
    let x = a.begin(snapshot(1), 5, true).unwrap();
    let y = b.begin(snapshot(1), 5, true).unwrap();
    let r = a.cancel(1, x).unwrap().without_attribution();
    assert_eq!(r.row(false, Target::Verified { draft: y, file: 9, revision: 6, equal: true }), Row::Doubt);
}

#[test]
fn k02_read_remembers() {
    let mut r = Read::new(1, 2).unwrap();
    assert!(r.piece(1, 1, 1).is_err());
    assert!(r.piece(1, 0, 2).is_err());
    assert!(!r.complete());
}

#[test]
fn k03_overlapping_read() {
    let mut r = Read::new(1, 2).unwrap();
    r.piece(1, 0, 1).unwrap();
    assert!(r.piece(1, 0, 1).is_err());
}

#[test]
fn k04_expect_equal() {
    let mut d = desk(1);
    d.end();
    assert_eq!(d.expect(1), Err(Error::Stale));
}

// k05 and k06 deliberately violate caller obligations. These are backup
// checks only. Never mix disk streams or fork a live storage service.
#[test]
fn k05_reject_proof_from_older_storage() {
    let (mut d, mut s) = (desk(2), storage(1));
    d.end();
    s.end(false);
    d.expect(3).unwrap();
    s.barrier(3).unwrap();
    assert_eq!(d.reconnect(s.recovered(3).unwrap()), Err(Error::Stale));
}

#[test]
fn k06_serial_jump() {
    let (mut d, mut s, mut other) = (desk(1), storage(1), storage(1));
    let o = dispatch(&mut d, 1);
    d.receive(s.probe(o.ticket()).unwrap()).unwrap();
    let o = dispatch(&mut d, 1);
    assert_eq!(other.accept(o, 5), Err(Error::Stale));
}

fn two_orders(publishing: bool) -> (Storage, Order, Order) {
    let (mut d, mut s) = (desk(1), storage(1));
    let a = dispatch(&mut d, 1);
    d.receive(s.probe(a.ticket()).unwrap()).unwrap();
    let b = dispatch(&mut d, 1);
    s.accept(b, 5).unwrap();
    if publishing {
        s.publish(b.ticket()).unwrap();
    }
    (s, a, b)
}

#[test]
fn k08_refuse_ticket() {
    let (mut s, a, _) = two_orders(false);
    assert_eq!(s.refuse(a.ticket()), Err(Error::Stale));
}

#[test]
fn k09_confirm_zero() {
    let (mut s, _, b) = two_orders(true);
    assert!(s.confirm(b.ticket(), 0).is_err());
    assert_eq!(s.stage(), Stage::Doubt);
}

#[test]
fn n01_reconnect_awaiting() {
    let (mut d, mut s) = (desk(1), storage(1));
    d.end();
    s.end(false);
    d.expect(2).unwrap();
    s.barrier(2).unwrap();
    let p = s.recovered(2).unwrap();
    d.end();
    s.end(false);
    assert_eq!(d.reconnect(p), Err(Error::Stale));
}

#[test]
fn n02_publish_ticket() {
    let (mut s, a, _) = two_orders(false);
    assert_eq!(s.publish(a.ticket()), Err(Error::Stale));
}

#[test]
fn n03_confirm_ticket() {
    let (mut s, a, _) = two_orders(true);
    assert_eq!(s.confirm(a.ticket(), 6), Err(Error::Stale));
}

#[test]
fn n04_recovered_birth() {
    let mut s = storage(1);
    s.end(false);
    s.barrier(2).unwrap();
    s.end(false);
    s.barrier(3).unwrap();
    assert_eq!(s.recovered(2), Err(Error::Stale));
}

#[test]
fn n05_barrier_equal() {
    let mut s = storage(1);
    s.end(false);
    s.barrier(2).unwrap();
    s.end(false);
    assert_eq!(s.barrier(2), Err(Error::Stale));
}

#[test]
fn n06_expect_awaiting() {
    let mut d = desk(1);
    d.end();
    d.expect(2).unwrap();
    assert_eq!(d.expect(3), Err(Error::Stale));
}

#[test]
fn n07_dirty_undo() {
    let mut d = desk(1);
    let mut s = storage(1);
    let o = dispatch(&mut d, 1);
    s.accept(o, 5).unwrap();
    s.publish(o.ticket()).unwrap();
    let r = d.receive(s.confirm(o.ticket(), 6).unwrap()).unwrap();
    assert!(r.dirty(30, false, Target::Unknown));
}

#[test]
fn n08_deleted_draft() {
    let mut d = desk(1);
    let x = d.begin(snapshot(1), 5, true).unwrap();
    let y = d.begin(snapshot(2), 5, true).unwrap();
    let r = d.cancel(1, x).unwrap().without_attribution();
    assert_eq!(r.row(false, Target::Deleted { draft: y, file: 9 }), Row::Doubt);
}

#[test]
fn n09_abandon_zero() {
    let mut d = desk(1);
    let x = d.begin(snapshot(1), 5, true).unwrap();
    d.abandon(1, 0);
    assert_eq!(d.progress(1, x), Ok(0));
}

#[test]
fn n10_begin_zero() {
    let mut d = desk(1);
    for s in
        [Save { owner: 0, ..snapshot(1) }, Save { grant: 0, ..snapshot(1) }, Save { file: 0, ..snapshot(1) }]
    {
        assert_eq!(d.begin(s, 5, true), Err(Error::Invalid));
    }
    assert_eq!(d.begin(Save { base: 0, ..snapshot(1) }, 0, true), Err(Error::Invalid));
}

#[test]
fn n11_new_zero() {
    assert!(Desk::new(0).is_err());
    assert!(Storage::new(0).is_err());
    assert!(Read::new(0, 1).is_err());
}

#[test]
fn n12_read_max() {
    assert!(Read::new(1, MAX_BYTES).is_ok());
    assert!(Read::new(1, MAX_BYTES + 1).is_err());
}

#[test]
fn n13_cancel_other_while_sent() {
    let mut d = desk(1);
    let x = d.begin(snapshot(2), 5, true).unwrap();
    dispatch(&mut d, 1);
    assert!(d.cancel(2, x).is_ok());
}

#[test]
fn overlapping_send_discards_only_the_affected_draft() {
    let mut desk = desk(1);
    let a = desk.begin(Save { bytes: 2, ..snapshot(1) }, 5, true).unwrap();
    let b = desk.begin(Save { bytes: 2, ..snapshot(2) }, 5, true).unwrap();
    desk.send(1, a, 0, 1).unwrap();
    assert_eq!(desk.send(1, a, 0, 1), Err(Error::WrongPiece));
    assert_eq!(desk.progress(1, a), Err(Error::Stale));
    assert_eq!(desk.take(1, a, 11, 31), Err(Error::Stale));
    assert_eq!(desk.progress(2, b), Ok(0));
    assert_eq!(desk.reserved(), 2);
}
