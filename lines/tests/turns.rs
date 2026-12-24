//! The kernel's rules for turns, checked without the kernel.
extern crate alloc;
#[path = "../../kernel/src/turns.rs"]
#[allow(dead_code)]
mod turns;
use turns::Turns;

fn own(ready: &[usize]) -> impl Fn(usize) -> Option<usize> + '_ {
    |i| ready.contains(&i).then_some(i)
}

#[test]
fn a_turn_goes_back_to_its_giver_only() {
    let (attacker, victim, service) = (1, 2, 3);
    let mut t = Turns::new();
    // The service still works for the attacker when the victim's turn comes, and the victim asks.
    assert_eq!(t.next(own(&[victim, service])), Some(victim));
    t.give(victim, service);
    assert_eq!(t.next(own(&[service])), Some(service));
    t.give_back(attacker); // answered first, but it wasn't its turn
    assert_eq!(t.next(own(&[attacker, service])), Some(service));
    t.give_back(victim);
    assert_eq!(t.next(own(&[attacker, victim])), Some(victim));
    // Through two services, and back the same way.
    t.give(victim, service);
    t.give(service, 4);
    t.give_back(service);
    assert_eq!(t.current(), Some(service));
    t.give_back(victim);
    assert_eq!(t.current(), Some(victim));
    // After a tick, there is nothing to give back.
    t.give(victim, service);
    t.tick();
    t.give_back(victim);
    assert_eq!(t.current(), None);
}

#[test]
fn a_big_family_gets_one_share() {
    // 5 is alone. 10 to 25 all belong to 10. Everyone uses whole turns.
    let family = |i: usize| match i { 5 => Some(5), 10..=25 => Some(10), _ => None };
    let (mut t, mut had) = (Turns::new(), [0; 64]);
    for _ in 0..3200 {
        had[t.next(family).unwrap()] += 1;
        t.tick();
    }
    assert_eq!(had[5], 1600);
    assert!(had[10..=25].iter().all(|n| *n == 100), "{had:?}");
}

#[test]
fn a_late_start_gets_a_whole_turn_once() {
    let mut t = Turns::new();
    assert_eq!(t.next(own(&[1, 2])), Some(1));
    t.stop(); // just before the tick
    assert_eq!(t.next(own(&[1, 2])), Some(2));
    t.tick();
    assert_eq!(t.next(own(&[1, 2])), Some(2));
    t.tick();
    assert_eq!(t.next(own(&[1, 2])), Some(1));
}
