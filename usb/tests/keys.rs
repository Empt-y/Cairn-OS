use abi::key::*;
use usb::{describe::{find, Way, What}, keys::Keyboard};

fn typed(reports: &[[u8; 8]]) -> Vec<u8> {
    let (mut keyboard, mut out) = (Keyboard::default(), vec![]);
    reports.iter().for_each(|r| keyboard.report(r, |k| out.push(k)));
    out
}
fn press(changers: u8, usage: u8) -> Vec<u8> {
    typed(&[[changers, 0, usage, 0, 0, 0, 0, 0]])
}

/// The numbers are from the HID usage tables, page 7, and the letters are those of a British keyboard.
#[test]
fn every_key() {
    let plain: Vec<(u8, u8)> = (4..).zip(*b"abcdefghijklmnopqrstuvwxyz1234567890").chain([
        (0x28, ENTER), (0x29, ESCAPE), (0x2A, BACKSPACE), (0x2B, TAB), (0x2C, b' '), (0x2D, b'-'), (0x2E, b'='), (0x2F, b'['), (0x30, b']'), (0x32, b'#'), (0x33, b';'), (0x34, b'\''), (0x35, b'`'),
        (0x36, b','), (0x37, b'.'), (0x38, b'/'), (0x4A, HOME), (0x4B, PAGE_UP), (0x4C, DELETE), (0x4D, END), (0x4E, PAGE_DOWN), (0x4F, RIGHT), (0x50, LEFT), (0x51, DOWN), (0x52, UP),
        (0x54, b'/'), (0x55, b'*'), (0x56, b'-'), (0x57, b'+'), (0x58, ENTER), (0x63, b'.'), (0x64, b'\\'), (0x31, b'#')]).chain((0x59..).zip(*b"1234567890")).collect();
    for usage in 0..=255 {
        let expected: Vec<u8> = plain.iter().filter(|p| p.0 == usage).map(|p| p.1).collect();
        assert_eq!(press(0, usage), expected, "{usage:#x}");
        assert!(press(0xFF, usage).into_iter().all(exists));
    }
    for shift in [2, 0x20] {
        assert_eq!((press(shift, 4), press(shift, 0x1E), press(shift, 0x34), press(shift, 0x1F)), (b"A".to_vec(), b"!".to_vec(), b"@".to_vec(), b"\"".to_vec()));
    }
    for ctrl in [1, 0x10] {
        assert_eq!((press(ctrl, 6), press(ctrl, 0x16)), (vec![INTERRUPT], vec![19]));
    }
}
#[test]
fn several_at_once() {
    // While one is held, others come and go, and the order in a report means nothing.
    assert_eq!(typed(&[[0, 0, 4, 0, 0, 0, 0, 0], [0, 0, 4, 5, 0, 0, 0, 0], [0, 0, 5, 4, 0, 0, 0, 0], [0, 0, 5, 0, 0, 0, 0, 0], [0, 0, 5, 4, 0, 0, 0, 0]]), b"aba");
    // Too many to tell: nothing changes.
    assert_eq!(typed(&[[0, 0, 4, 0, 0, 0, 0, 0], [0, 0, 1, 1, 1, 1, 1, 1], [0, 0, 4, 0, 0, 0, 0, 0]]), b"a");
    // The same twice in one report counts once.
    assert_eq!(typed(&[[0, 0, 4, 4, 4, 0, 0, 0]]), b"a");
    // Shift goes with what is pressed while it is down, and Caps Lock stays.
    assert_eq!(typed(&[[2, 0, 4, 0, 0, 0, 0, 0], [0, 0, 4, 5, 0, 0, 0, 0], [0, 0, 0x39, 0, 0, 0, 0, 0], [0; 8], [0, 0, 4, 0, 0, 0, 0, 0], [2, 0, 5, 0, 0, 0, 0, 0]]), b"AbAb");
    let mut keyboard = Keyboard::default();
    for short in 0..8 {
        keyboard.report(&[0, 0, 4, 4, 4, 4, 4][..short.min(7)], |_| panic!("a report that is cut off"));
    }
}
#[test]
fn a_key_that_is_held() {
    let (mut keyboard, mut out) = (Keyboard::default(), vec![]);
    let mut pass = |keyboard: &mut Keyboard, ms: u32| (0..ms / 10).filter_map(|_| keyboard.pass(10)).collect::<Vec<u8>>();
    keyboard.report(&[0, 0, 4, 0, 0, 0, 0, 0], |k| out.push(k));
    assert_eq!((pass(&mut keyboard, 490), pass(&mut keyboard, 10), pass(&mut keyboard, 400)), (vec![], b"a".to_vec(), b"a".repeat(10)));
    // The last one counts, and letting go of an earlier one changes nothing.
    keyboard.report(&[0, 0, 4, 5, 0, 0, 0, 0], |k| out.push(k));
    keyboard.report(&[0, 0, 5, 0, 0, 0, 0, 0], |k| out.push(k));
    assert_eq!(pass(&mut keyboard, 540), b"bb");
    keyboard.report(&[0; 8], |k| out.push(k));
    assert_eq!((pass(&mut keyboard, 2000), out), (vec![], b"ab".to_vec()));
    // Shift and Caps Lock don't come again.
    keyboard.report(&[2, 0, 0x39, 0, 0, 0, 0, 0], |_| panic!());
    assert_eq!(pass(&mut keyboard, 2000), vec![]);
}

#[test]
fn descriptions() {
    let keyboard = [9, 2, 34, 0, 1, 7, 0, 0xA0, 50, 9, 4, 3, 0, 1, 3, 1, 1, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, 63, 0, 7, 5, 0x84, 3, 8, 0, 10];
    let way = Way { configuration: 7, interface: 3, endpoint: 4, packet: 8, interval: 10 };
    assert_eq!(find(&keyboard, What::Keyboard), Some(way));
    assert_eq!(find(&keyboard, What::Hub), None);
    // Cut off, or with any one byte changed: an answer that makes sense, or none.
    for n in 0..keyboard.len() {
        assert_eq!(find(&keyboard[..n], What::Keyboard), None, "{n}");
        for byte in 0..=255 {
            let mut changed = keyboard;
            changed[n] = byte;
            if let Some(w) = find(&changed, What::Keyboard) {
                assert!((1..16).contains(&w.endpoint) && (1..=1024).contains(&w.packet), "{w:?}");
            }
        }
    }
    // Another form of the same interface isn't on by itself.
    let mut other = keyboard;
    other[12] = 1;
    assert_eq!(find(&other, What::Keyboard), None);
}
