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
    assert_eq!(l.reserve(1, 0), Err(Refusal::Full));
    assert_eq!(l.identity(0), None);
}
