//! The driver in `apps/keyboard`, on a controller that exists only here. `rt` is the stand-in in `tests/rt`.
#[path = "../../apps/keyboard/src/controller.rs"]
mod controller;
#[path = "../../apps/keyboard/src/devices.rs"]
mod devices;

use controller::{Controller, Trouble};
use devices::Devices;
use rt::{with, Broken, Gadget, Machine, Options};

const FULL: u32 = 1;
const LOW: u32 = 2;
const HIGH: u32 = 3;

struct Bench(Devices);
impl Bench {
    fn new(options: Options, plugged: Vec<(&[usize], Gadget)>) -> Bench {
        let mut machine = Machine::new(options);
        plugged.into_iter().for_each(|(path, g)| machine.plug(path, Some(g)));
        machine.install();
        let Ok(controller) = Controller::open(rt::Usb) else { panic!("it can be used") };
        let mut bench = Bench(Devices::new(controller));
        bench.rounds(20);
        bench
    }
    fn rounds(&mut self, n: usize) {
        for _ in 0..n {
            if let Err(Trouble::Controller) = self.0.round() {
                panic!("the driver has given up");
            }
        }
    }
    fn plug(&mut self, path: &[usize], gadget: Option<Gadget>) {
        with(|m| m.plug(path, gadget));
        self.rounds(10);
    }
    /// What arrives when this is typed there.
    fn types(&mut self, path: &[usize], text: &str) -> String {
        with(|m| { m.typed.clear(); m.type_at(path, text) });
        self.rounds(text.len() * 2 + 30);
        with(|m| String::from_utf8_lossy(&m.typed).into_owned())
    }
}
fn bench(plugged: Vec<(&[usize], Gadget)>) -> Bench {
    Bench::new(Options::default(), plugged)
}
const TEXT: &str = "The quick brown fox jumps over the lazy dog\n";

#[test]
fn controllers_of_all_kinds() {
    for large in [false, true] {
        for own in [0, 1, 31, 33, 500, 1023] {
            for firmware in [None, Some(true), Some(false)] {
                let mut b = Bench::new(Options { large, own, firmware, ..Default::default() }, vec![(&[2], Gadget::keyboard(FULL, 8)), (&[3], Gadget::hub(HIGH, 4)), (&[3, 2], Gadget::keyboard(LOW, 8))]);
                assert_eq!(b.0.keyboards(), 2);
                assert_eq!(b.types(&[2], TEXT), TEXT);
                assert_eq!(b.types(&[3, 2], TEXT), TEXT);
            }
        }
    }
}
#[test]
fn what_cant_be_used_stays_with_the_firmware() {
    for options in [Options { off: true, ..Default::default() }, Options { unprotected: true, firmware: Some(true), ..Default::default() }] {
        Machine::new(options).install();
        let Err(why) = Controller::open(rt::Usb) else { panic!("it can't be used") };
        assert_eq!(why.is_none(), options.unprotected);
        assert!(options.off || with(|m| m.is_untouched()));
    }
}
#[test]
fn speeds_and_packets() {
    for (speed, packet) in [(LOW, 8), (FULL, 8), (FULL, 64), (HIGH, 64)] {
        let mut b = bench(vec![(&[1], Gadget::keyboard(speed, packet))]);
        assert_eq!(b.types(&[1], TEXT), TEXT, "{speed} {packet}");
    }
}
#[test]
fn hubs_in_a_row() {
    for speeds in [[HIGH, HIGH, HIGH], [FULL, FULL, FULL], [HIGH, FULL, FULL], [HIGH, HIGH, FULL]] {
        let path = [4, 3, 1, 2];
        let mut b = bench(speeds.iter().enumerate().map(|(i, s)| (&path[..i + 1], Gadget::hub(*s, 4))).chain([(&path[..], Gadget::keyboard(LOW, 8))]).collect());
        b.rounds(20);
        assert_eq!(b.types(&path, TEXT), TEXT, "{speeds:?}");
        // Pulling out the first takes all with it.
        assert_eq!(with(|m| m.slots()), 4);
        b.plug(&path[..1], None);
        assert_eq!((b.0.keyboards(), with(|m| m.slots())), (0, 0));
        // More in a row than USB allows are left alone.
        let long = [1, 1, 1, 1, 1, 1, 1, 1];
        let mut b = bench((1..8).map(|n| (&long[..n], Gadget::hub(HIGH, 2))).chain([(&long[..], Gadget::keyboard(LOW, 8)), (&[2][..], Gadget::keyboard(LOW, 8))]).collect());
        b.rounds(40);
        assert_eq!((b.0.keyboards(), with(|m| m.slots())), (1, 7));
    }
}
#[test]
fn others_are_left_alone() {
    let mut b = bench(vec![(&[1], Gadget::other(HIGH)), (&[2], Gadget::hub(HIGH, 4)), (&[2, 1], Gadget::other(FULL)), (&[2, 2], Gadget::keyboard(FULL, 8)), (&[5], Gadget::keyboard(4, 64))]);
    assert_eq!(b.0.keyboards(), 1);
    assert_eq!(with(|m| m.slots()), 2, "only the hub and the keyboard have slots");
    assert_eq!(b.types(&[2, 2], TEXT), TEXT);
}
#[test]
fn in_and_out() {
    let mut b = bench(vec![(&[2], Gadget::hub(HIGH, 4))]);
    for i in 0..60 {
        let path: &[usize] = [&[1][..], &[2, 1], &[2, 4]][i % 3];
        b.plug(path, Some(Gadget::keyboard(if i % 2 == 0 { LOW } else { FULL }, 8)));
        assert_eq!(b.types(path, "abc"), "abc", "{i}");
        // A key is down when it is pulled out. Then it mustn't go on for ever.
        with(|m| m.at(path).unwrap().report(&[0, 0, 4, 0, 0, 0, 0, 0]));
        b.rounds(3);
        b.plug(path, None);
        with(|m| m.typed.clear());
        b.rounds(100);
        assert_eq!(with(|m| m.typed.len()), 0);
        assert_eq!((b.0.keyboards(), with(|m| m.slots())), (0, 1));
    }
    // Out and in again, before anybody has looked.
    b.plug(&[1], Some(Gadget::keyboard(LOW, 8)));
    with(|m| { m.plug(&[1], None); m.plug(&[1], Some(Gadget::keyboard(LOW, 8))) });
    b.rounds(20);
    assert_eq!(b.types(&[1], TEXT), TEXT);
}
#[test]
fn more_than_there_is_room_for() {
    let hubs: Vec<[usize; 2]> = (1..=7).flat_map(|p| [[1, p], [2, p], [3, p]]).collect();
    let mut all: Vec<(&[usize], Gadget)> = vec![(&[1], Gadget::hub(HIGH, 7)), (&[2], Gadget::hub(HIGH, 7)), (&[3], Gadget::hub(HIGH, 7))];
    all.extend(hubs.iter().map(|p| (&p[..], Gadget::keyboard(FULL, 8))));
    let mut b = bench(all);
    b.rounds(50);
    assert_eq!(b.0.keyboards(), controller::MOST - 3);
    assert_eq!(b.types(&[1, 1], TEXT), TEXT);
}
#[test]
fn what_devices_refuse() {
    // A keyboard that doesn't know the simple form, or how to be quiet, works all the same.
    for request in [0x0A, 0x0B] {
        let mut b = bench(vec![(&[1], Gadget::keyboard(LOW, 8).broken(Broken::Refuses(request)))]);
        assert_eq!(b.types(&[1], TEXT), TEXT, "{request}");
    }
    // One that can't be set up keeps nobody else from it.
    for broken in [Broken::Refuses(6), Broken::Refuses(9), Broken::Silent, Broken::Ignores(6), Broken::Ignores(9)] {
        let mut b = bench(vec![(&[1], Gadget::keyboard(LOW, 8).broken(broken)), (&[2], Gadget::keyboard(LOW, 8))]);
        assert_eq!((b.0.keyboards(), with(|m| m.slots())), (1, 1), "{broken:?}");
        assert_eq!(b.types(&[2], TEXT), TEXT, "{broken:?}");
        assert!(with(|m| m.now) < 60_000, "{broken:?}");
    }
}
#[test]
fn faults_on_the_way() {
    let mut b = bench(vec![(&[1], Gadget::keyboard(LOW, 8))]);
    for faults in [1, 5, 3, 15] {
        with(|m| m.at(&[1]).unwrap().faults = faults);
        assert_eq!(b.types(&[1], TEXT), TEXT, "{faults}");
    }
}
#[test]
fn a_long_time() {
    // Every ring comes round many times.
    let mut b = bench(vec![(&[1], Gadget::hub(HIGH, 2)), (&[1, 1], Gadget::keyboard(FULL, 8))]);
    let text = TEXT.repeat(30);
    assert_eq!(b.types(&[1, 1], &text), text);
}
#[test]
fn mad_devices() {
    // They say anything at all. The driver neither panics nor gives up, and the next keyboard still works.
    for seed in 0..400u64 {
        let mad = |g: Gadget, n: u64| g.broken(Broken::Mad(seed * 7919 + n));
        let mut b = bench(vec![(&[1], mad(Gadget::keyboard(FULL, 8), 1)), (&[2], mad(Gadget::hub(HIGH, 4), 2)), (&[3], mad(Gadget::other(FULL), 3))]);
        b.rounds(60);
        for port in 1..=3 {
            b.plug(&[port], None);
        }
        b.rounds(60);
        b.plug(&[4], Some(Gadget::keyboard(LOW, 8)));
        assert_eq!(b.types(&[4], "abc"), "abc", "{seed}");
        assert_eq!((b.0.keyboards(), with(|m| m.slots())), (1, 1), "{seed}");
    }
}
