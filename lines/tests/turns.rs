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
fn forget_interior_givers_and_stop_only_if_current_leaves() {
    let mut t = Turns::new();
    t.next(own(&[1]));
    for i in 1..6 {
        t.give(i, i + 1);
    }
    let mut gone = [false; lines::PLACES];
    gone[2] = true;
    gone[4] = true;
    gone[5] = true;
    t.forget(&gone);
    assert_eq!(t.current(), Some(6));
    for (to, expected) in [(5, 6), (4, 6), (1, 6), (3, 3), (2, 3), (1, 1)] {
        t.give_back(to);
        assert_eq!(t.current(), Some(expected));
    }
    t.give(1, 2);
    t.forget(&gone);
    t.give_back(1);
    assert_eq!(t.current(), None);
    let next = t.next(own(&[1, 2, 3])).unwrap();
    t.tick();
    assert_eq!(t.current(), Some(next));
    t.tick();
    assert_eq!(t.current(), None);
}

#[test]
fn reused_round_robin_positions_get_one_turn_per_round() {
    for same_family in [false, true] {
        for reused in 0..lines::PLACES {
            let mut t = Turns::new();
            let family = |i| Some(if same_family { 0 } else { i });
            assert_eq!(t.next(|i| if i == reused { family(i) } else { None }), Some(reused));
            t.tick();
            let mut gone = [false; lines::PLACES];
            gone[reused] = true;
            t.forget(&gone);
            for _ in 0..2 {
                let mut seen = [false; lines::PLACES];
                for _ in 0..lines::PLACES {
                    let next = t.next(family).unwrap();
                    assert!(!seen[next]);
                    seen[next] = true;
                    t.tick();
                }
                assert!(seen.iter().all(|s| *s));
            }
        }
    }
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
