use super::*;

#[test]
fn last_birth_and_last_reply_do_not_wrap() {
    let mut seats = [Seat::EMPTY; PLACES];
    let mut slots: Box<[[Thing; SLOTS]; PLACES]> = vec![[Thing::Empty; SLOTS]; PLACES].try_into().unwrap();
    let mut entries: Box<[[Entry; LINES]; PLACES]> = vec![[Entry::Free; LINES]; PLACES].try_into().unwrap();
    seats[63].id = Id(u64::MAX - 64);
    let mut l = Lines { seats: &mut seats, slots: &mut slots, entries: &mut entries };
    l.enter(0);
    let last = l.reserve(0, 63).unwrap();
    assert_eq!(last.0, u64::MAX);
    l.cancel(0, last).unwrap();
    assert_eq!(l.reserve(0, 63), Err(Refusal::Full));
    l.enter(63);
    assert_eq!(l.identity(63), None);

    let other = l.reserve(0, 1).unwrap();
    let child = l.start(0, other).unwrap();
    l.seats[0].asked = LAST_SERIAL - 1;
    l.ask(0, child, None, 0).unwrap();
    assert_eq!(l.take(1, 0).unwrap().serial, LAST_SERIAL);
    l.answer(1, 0, LAST_SERIAL, None).unwrap();
    let loan = l.make_shared(0, 10).unwrap();
    l.ask(0, child, Some(loan), 0).unwrap();
    assert_eq!(l.take(1, 0), Err(Refusal::Full));
    assert_eq!(l.seats[0].asked, LAST_SERIAL);
    assert_eq!(l.thing(1, 0), Thing::Empty);
    assert_eq!(l.answer(1, 0, LAST_SERIAL, None), Err(Refusal::NotWaiting));

    // Place zero reaches the overflow boundary exactly one past MAX - 64.
    l.leave(0);
    l.enter(1);
    l.seats[0].id = Id(u64::MAX - 63);
    assert_eq!(l.vacant(0), Err(Refusal::Full));
    assert_eq!(l.reserve(1, 0), Err(Refusal::Full));
    assert_eq!(l.identity(0), None);
}


#[test]
fn family_and_saved_replies_end_at_their_own_boundaries() {
    let mut seats = [Seat::EMPTY; PLACES];
    let mut slots: Box<[[Thing; SLOTS]; PLACES]> = vec![[Thing::Empty; SLOTS]; PLACES].try_into().unwrap();
    let mut entries: Box<[[Entry; LINES]; PLACES]> = vec![[Entry::Free; LINES]; PLACES].try_into().unwrap();
    let mut l = Lines { seats: &mut seats, slots: &mut slots, entries: &mut entries };
    l.enter(0);
    let root = l.identity(0).unwrap();
    assert_eq!(l.seats[0].family, root);
    assert!(!l.child(63, root)); // an unused seat and a root's parent both have id zero
    l.enter(1);
    let desk = l.put(0, Thing::Child { place: 1 }).unwrap();
    l.enter(2);
    l.put(1, Thing::Child { place: 2 }).unwrap();
    assert_eq!(l.seats[2].family, l.seats[1].id);
    let target = l.reserve(0, 3).unwrap();
    l.ask_for(0, desk, target, 1).unwrap();
    l.stop_waiting(0);
    assert_eq!(l.seats[0].reply, None);
    l.ask_for(0, desk, target, 2).unwrap();
    let q = l.take(1, 0).unwrap();
    l.cancel(0, target).unwrap();
    assert_eq!(l.seats[0].reply, None);
    assert!(l.is_waiting(1, 0, q.serial));
    l.answer(1, 0, q.serial, None).unwrap();
    l.ask(0, desk, None, 3).unwrap();
    l.leave(0);
    assert_eq!(l.seats[0].family, NONE);
    assert_eq!(l.seats[0].reply, None);
    // NONE.place() is zero. Exercise a root whose own place differs.
    l.enter(63);
    l.leave(63);
    assert_eq!(l.seats[63].family, NONE);
}
