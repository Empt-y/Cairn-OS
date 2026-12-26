use terminal::Utf8;

fn letters(bytes: &[u8]) -> String {
    let (mut utf8, mut out) = (Utf8::default(), String::new());
    bytes.iter().for_each(|b| utf8.push(*b, |c| out.push(c)));
    out
}

#[test]
fn every_letter_arrives_with_its_last_byte() {
    for c in '\0'..=char::MAX {
        let (mut utf8, mut buffer, mut got) = (Utf8::default(), [0; 4], Vec::new());
        let bytes = c.encode_utf8(&mut buffer).as_bytes();
        for (i, b) in bytes.iter().enumerate() {
            assert!(got.is_empty(), "{c:?} came early");
            utf8.push(*b, |c| got.push(c));
            assert_eq!(got.len(), (i + 1 == bytes.len()) as usize, "{c:?}");
        }
        assert_eq!(got, [c]);
    }
}

/// The standard library is the other opinion. Only for a letter that never ends do we wait.
#[test]
fn broken_bytes_are_replaced_as_everywhere_else() {
    let some = [0, b'a', b'\n', 0x13, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xA9, 0xBF, 0xC0, 0xC2, 0xC3, 0xE0, 0xE2, 0xED, 0xEF, 0xF0, 0xF4, 0xF5, 0xFF];
    for a in some { for b in some { for c in some { for d in some {
        let bytes = [a, b, c, d, b'.'];
        assert_eq!(letters(&bytes), String::from_utf8_lossy(&bytes), "{bytes:x?}");
    } } } }
}

#[test]
fn a_letter_that_is_cut_off_swallows_nothing() {
    assert_eq!(letters(b"\xE2\x82\n> \x0c"), "\u{fffd}\n> \x0c");
    let (mut utf8, mut out) = (Utf8::default(), String::new());
    utf8.push(0xE2, |c| out.push(c));
    utf8.clear();
    "\u{e9}!".bytes().for_each(|b| utf8.push(b, |c| out.push(c)));
    assert_eq!(out, "\u{e9}!");
}
