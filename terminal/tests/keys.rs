use abi::key::*;
use terminal::Keys;

fn expected(code: u8, extended: bool, shift: bool, ctrl: bool) -> Option<u8> {
    if extended {
        return match code {
            0x1c => Some(ENTER),
            0x35 => Some(b'/'),
            0x47 => Some(HOME),
            0x48 => Some(UP),
            0x49 => Some(PAGE_UP),
            0x4b => Some(LEFT),
            0x4d => Some(RIGHT),
            0x4f => Some(END),
            0x50 => Some(DOWN),
            0x51 => Some(PAGE_DOWN),
            0x53 => Some(DELETE),
            _ => None,
        };
    }
    let ascii = match code {
        1 => return Some(ESCAPE),
        14 => return Some(BACKSPACE),
        15 => return Some(TAB),
        28 => return Some(ENTER),
        0x37 => return Some(b'*'),
        0x39 => return Some(b' '),
        0x56 => return Some(if shift { b'|' } else { b'\\' }),
        0x47..=0x53 => return Some(b"789-456+1230."[(code - 0x47) as usize]),
        2..=13 => b"1234567890-="[(code - 2) as usize],
        16..=27 => b"qwertyuiop[]"[(code - 16) as usize],
        30..=41 => b"asdfghjkl;'`"[(code - 30) as usize],
        43..=53 => b"#zxcvbnm,./"[(code - 43) as usize],
        _ => return None,
    };
    if ctrl {
        return match ascii {
            b'h' | b'i' | b'j' | b'm' => None,
            b'a'..=b'z' => Some(ascii - 96),
            _ => None,
        };
    }
    if !shift {
        return Some(ascii);
    }
    match code {
        4 => None,
        2..=13 => Some(b"!\" $%^&*()_+"[(code - 2) as usize]),
        26..=27 => Some(b"{}"[(code - 26) as usize]),
        39 => Some(b':'),
        40 => Some(b'@'),
        41 => None,
        43 => Some(b'~'),
        51..=53 => Some(b"<>?"[(code - 51) as usize]),
        _ => Some(ascii.to_ascii_uppercase()),
    }
}

#[test]
fn every_scan_code() {
    assert_eq!([DELETE, HOME, END, PAGE_UP, PAGE_DOWN, TAB, INTERRUPT], [0x85, 0x86, 0x87, 0x88, 0x89, 9, 3]);
    for shift in [false, true] {
        for ctrl in [false, true] {
            for ext in [false, true] {
                for code in 0..=255 {
                    let mut keys = Keys::default();
                    if shift {
                        keys.scan(0x2a);
                    }
                    if ctrl {
                        keys.scan(0x1d);
                    }
                    if ext {
                        keys.scan(0xe0);
                    }
                    assert_eq!(
                        keys.scan(code),
                        expected(code, ext, shift, ctrl),
                        "scan {code:02x}, shift {shift}, ctrl {ctrl}, extended {ext}"
                    );
                }
            }
        }
    }
}

#[test]
fn modifier_state_and_pause() {
    let mut keys = Keys::default();
    // Both Ctrl keys. Releasing just one must not turn Ctrl+C into 'c'.
    for c in [0x1d, 0xe0, 0x1d, 0x9d] {
        assert_eq!(keys.scan(c), None);
    }
    assert_eq!(keys.scan(0x2e), Some(INTERRUPT));
    keys.scan(0xe0);
    keys.scan(0x9d);
    assert_eq!(keys.scan(0x2e), Some(b'c'));
    for c in [0x2a, 0x36, 0xaa, 0xe0, 0xb6] {
        assert_eq!(keys.scan(c), None);
    }
    assert_eq!(keys.scan(0x10), Some(b'Q'));
    keys.scan(0x3a);
    assert_eq!(keys.scan(0x10), Some(b'q'));
    keys.scan(0xb6);
    for c in [0xe1, 0x1d, 0x45, 0xe1, 0x9d, 0xc5] {
        assert_eq!(keys.scan(c), None);
    }
    assert_eq!(keys.scan(0x10), Some(b'Q'));
    assert_eq!(keys.scan(2), Some(b'1'));
}

fn serial(data: &[u8]) -> Vec<u8> {
    let mut keys = Keys::default();
    data.iter().filter_map(|&b| keys.serial(b)).collect()
}

#[test]
fn serial_keys_and_recovery() {
    assert_eq!(serial(b"\x1b[A\x1b[B\x1b[C\x1b[D\x1b[H\x1b[F"), [UP, DOWN, RIGHT, LEFT, HOME, END]);
    assert_eq!(
        serial(b"\x1b[1~\x1b[3~\x1b[4~\x1b[5~\x1b[6~\x1b[7~\x1b[8~"),
        [HOME, DELETE, END, PAGE_UP, PAGE_DOWN, HOME, END]
    );
    assert_eq!(serial(b"\x1b[2~\x1b[15~\x1b[1;5~\x1b[Zok~"), b"ok~");
    assert_eq!(serial(b"\x1b[33\x1b[H!\x1b[\x03x\x1b"), [HOME, b'!', INTERRUPT, b'x']);
    assert_eq!(serial(b"\x1b[3\r\x7f\n\x1bq"), [ENTER, BACKSPACE, ENTER, b'q']);
    for i in 1..=26 {
        assert_eq!(serial(&[i]), [if i == 13 { ENTER } else { i }]);
    }
    let mut keys = Keys::default();
    keys.serial(27);
    keys.scan(0xe0);
    keys.serial(b'[');
    assert_eq!(keys.scan(0x53), Some(DELETE));
    assert_eq!(keys.serial(b'F'), Some(END));
}

#[test]
fn serial_table_for_every_byte() {
    for prefix in [b"".as_slice(), b"\x1b", b"\x1b["] {
        for byte in 0..=255u8 {
            let expected = match byte {
                0 | 27..=31 | 128..=255 => None,
                8 | 127 => Some(BACKSPACE),
                9 => Some(TAB),
                10 | 13 => Some(ENTER),
                1..=26 => Some(byte),
                b'[' if prefix == b"\x1b" => None,
                _ if prefix == b"\x1b[" => match byte {
                    b'A' => Some(UP),
                    b'B' => Some(DOWN),
                    b'C' => Some(RIGHT),
                    b'D' => Some(LEFT),
                    b'F' => Some(END),
                    b'H' => Some(HOME),
                    _ => None,
                },
                _ => Some(byte),
            };
            let mut keys = Keys::default();
            for &b in prefix {
                assert_eq!(keys.serial(b), None);
            }
            assert_eq!(keys.serial(byte), expected, "prefix {prefix:?}, byte {byte}");
        }
    }
    assert!(serial(b"\xc3\x85").is_empty());
}

#[test]
fn fake_shift_and_modifier_releases() {
    let cases: &[(&[u8], &[u8])] = &[
        (&[0x2a, 0xe0, 0xaa, 0xe0, 0x53, 0xe0, 0xd3, 0xe0, 0x2a, 0x10], &[DELETE, b'Q']),
        (&[0xe0, 0x2a, 0xe0, 0x53, 0x10], &[DELETE, b'q']),
        (&[0x2a, 0x36, 0xb6, 0x10], b"Q"),
        (&[0x3a, 0xba, 0x10, 0x3a, 0xba, 0x10], b"Qq"),
        (&[0x1d, 0xe1, 0x1d, 0x45, 0xe1, 0x9d, 0xc5, 0x2e], &[INTERRUPT]),
    ];
    for &(codes, expected) in cases {
        let mut keys = Keys::default();
        let result: Vec<u8> = codes.iter().filter_map(|&c| keys.scan(c)).collect();
        assert_eq!(result, expected, "codes {codes:02x?}");
    }
}
