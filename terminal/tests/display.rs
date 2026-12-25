use abi::row::{self, cell};
use terminal::display::{echo, Shown};

#[test]
fn cursor_inverts_letter_and_keeps_cache_identity() {
    let e = cell('e', row::GOOD);
    let plain = Shown::new(e, false);
    let cursor = Shown::new(e, true);
    assert_ne!(cursor, plain);
    assert_ne!(cursor, Shown::new(cell('l', row::GOOD), true));
    assert_eq!(cursor.code(), u32::from('e'));
    assert_eq!(cursor.color(), row::GOOD);
    assert_eq!(Shown::new(cell('?', row::BAD), true).color(), row::BAD);
    assert_eq!(Shown::new(cell('>', row::PLAIN), true).color(), row::PLAIN);
    assert_eq!(plain.color(), row::GOOD);
    assert_eq!(Shown::new(cell('€', row::BAD), true).code(), 0x20ac);
    let blank = Shown::new(row::BLANK, true);
    assert_eq!(blank.color(), row::ACCENT);
    for y in 0..11 {
        for x in 0..6 {
            let block = x <= 4 && y >= 1 && y <= 8;
            assert_eq!(blank.dot(x, y, false), block);
            for glyph in [false, true] {
                assert_eq!(plain.dot(x, y, glyph), glyph);
                assert_eq!(cursor.dot(x, y, glyph), if block { !glyph } else { glyph });
            }
        }
    }
}

#[test]
fn scale_on_upright_screens() {
    use terminal::display::scale;
    assert_eq!(scale(768, 1366, 6), 1);
    assert_eq!(scale(1920, 1080, 6), 2);
    assert_eq!(scale(3840, 2160, 6), 5);
    for (w, h, expected) in [
        (1280, 800, 2),
        (1600, 1200, 3),
        (2560, 2048, 5),
        (1080, 1920, 2),
        (1366, 768, 1),
        (1024, 768, 1),
        (800, 600, 1),
    ] {
        assert_eq!(scale(w, h, 6), expected, "{w} by {h}");
    }
    for w in 504..=2160 {
        let factor = scale(w, 2160, 6);
        assert!(w / (factor * 6) >= 84);
        assert!((factor + 1) * 6 * 84 > w);
    }
}

#[test]
fn slow_serial_truncates_only_the_copy() {
    let mut row = [cell('x', row::PLAIN); row::MAX_COLUMNS];
    row[0] = cell('é', row::BAD);
    for budget in 0..=row.len() {
        let mut calls = 0;
        let mut bytes = Vec::new();
        echo(
            &row,
            || {
                calls += 1;
                calls <= budget
            },
            |byte| bytes.push(byte),
        );
        let mut expected = vec![b'x'; budget];
        if budget > 0 {
            expected[0] = b'?';
        }
        expected.extend_from_slice(b"\r\n");
        assert_eq!(bytes, expected);
        assert_eq!(calls, (budget + 1).min(row.len()));
    }
    echo(&[], || panic!("query read clock"), |_| panic!("query emitted bytes"));
}
