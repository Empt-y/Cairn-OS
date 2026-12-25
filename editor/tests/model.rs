//! Apply only the rows offered by the editor to a simulated screen. Rebuild
//! the expected frame from raw bytes, without Document::window or position.
use abi::{
    key,
    row::{self, Cell, BLANK},
};
use editor::{Editor, REDO, UNDO};
use text::Loader;

fn random(state: &mut u32) -> usize {
    *state = state.wrapping_mul(1664525).wrapping_add(1013904223);
    (*state >> 8) as usize
}

// The fixture has isolated broken bytes, NUL and precomposed e-acute.
// No generated key adds a high byte. Deleting a separator between two
// malformed runs is refused, so no new malformed run can form.
fn lines(bytes: &[u8], cursor: usize) -> (Vec<Vec<Cell>>, usize, usize) {
    let mut rows = vec![Vec::new()];
    let mut at = 0;
    let mut stop = None;
    loop {
        if at == cursor {
            stop = Some((rows.len() - 1, rows.last().unwrap().len()));
        }
        if at == bytes.len() {
            break;
        }
        let b = bytes[at];
        if matches!(b, b'\r' | b'\n') {
            if bytes[at..].starts_with(b"\r\n") {
                at += 1;
            }
            rows.push(Vec::new());
        } else {
            let c = match b {
                32..=126 => row::cell(b as char, 0),
                b'\t' => row::cell('>', 4),
                0 | 0xff => row::cell('?', 3),
                0xc3 => {
                    assert_eq!(bytes[at + 1], 0xa9);
                    at += 1;
                    row::cell('?', 3)
                }
                _ => panic!("unexpected fixture byte {b}"),
            };
            rows.last_mut().unwrap().push(c);
        }
        at += 1;
    }
    let (r, c) = stop.unwrap();
    (rows, r, c)
}

fn label(buffer: &mut [Cell], s: &str, color: u8) {
    for (out, ch) in buffer.iter_mut().zip(s.chars()) {
        *out = row::cell(ch, color);
    }
}

#[test]
fn changed_rows_match_fresh_picture() {
    let choices = [
        b'a',
        b'x',
        b'?',
        b'>',
        b' ',
        key::ENTER,
        key::TAB,
        key::BACKSPACE,
        key::DELETE,
        key::LEFT,
        key::RIGHT,
        key::UP,
        key::DOWN,
        key::END,
        key::HOME,
        key::PAGE_UP,
        key::PAGE_DOWN,
        UNDO,
        REDO,
        key::ESCAPE,
        0x85,
        0,
        255,
    ];
    for seed in [17, 0x610c, 0xbad5eed, 0xc001cafe] {
        let mut rng = seed;
        let mut loader = Loader::new().unwrap();
        loader.push(b"abc\t>\xffx\0caf\xc3\xa9?\r\nsecond\n\r").unwrap();
        loader.push(&[b'L'; 180]).unwrap();
        for _ in 0..16 {
            loader.push(b"\r\none\ntwo").unwrap();
        }
        let mut e = Editor::new(loader).unwrap();
        let mut size = (40, 5);
        let mut screen = Vec::new();
        let mut cursor = None;
        let (mut top, mut left) = (0, 0);
        let mut message = None;
        let mut depth = 0usize;
        for step in 0..3000 {
            let next =
                if step % 37 == 0 { (40 + random(&mut rng) % 81, 4 + random(&mut rng) % 14) } else { size };
            let resize = screen.is_empty() || size != next;
            if resize {
                size = next;
                screen = vec![vec![BLANK; size.0]; size.1];
                cursor = None;
            }
            let (w, h) = size;
            let mut previous = None;
            e.picture(size, |y, row, c| {
                if let Some(last) = previous {
                    assert!(last < y);
                }
                if !resize {
                    assert_ne!(row, screen[y], "unchanged row {y}");
                }
                screen[y].copy_from_slice(row);
                previous = Some(y);
                cursor = c;
                true
            })
            .unwrap();
            let bytes: Vec<_> = e.document().pieces().flatten().copied().collect();
            let at = e.document().cursor();
            let (all, r, c) = lines(&bytes, at);
            let height = h - 2;
            top = top.clamp((r + 1).saturating_sub(height), r);
            left = left.clamp((c + 1).saturating_sub(w), c);
            assert_eq!(cursor, Some((c - left, r - top)), "seed {seed} step {step}");
            let mut expected = vec![vec![BLANK; w]; h];
            for (out, line) in expected.iter_mut().take(height).zip(all.iter().skip(top)) {
                for (target, actual) in out.iter_mut().zip(line.iter().skip(left)) {
                    *target = *actual;
                }
            }
            match message {
                Some(s) => label(&mut expected[h - 2], s, 3),
                None => label(&mut expected[h - 2], "Ctrl+Q leave  Ctrl+Z undo  Ctrl+Y redo", 1),
            }
            let state = if depth == 0 { "not changed" } else { "changed" };
            label(&mut expected[h - 1], &format!("Line {} Col {}  {state}", r + 1, c + 1), 0);
            for y in 0..h {
                assert_eq!(screen[y], expected[y], "seed {seed} step {step} row {y}");
            }
            let k = choices[random(&mut rng) % choices.len()];
            let edits = e.document().edits();
            assert!(!e.key(k));
            if edits != e.document().edits() {
                if k == UNDO {
                    depth -= 1;
                } else {
                    depth += 1;
                }
                message = None;
            } else {
                message = match k {
                    UNDO => Some("Nothing more to undo."),
                    REDO => Some("Nothing more to redo."),
                    key::DELETE if at == bytes.len() => None,
                    key::BACKSPACE if at == 0 => None,
                    key::DELETE | key::BACKSPACE => {
                        let b = bytes[if k == key::DELETE { at } else { at - 1 }];
                        if b == 0 || b >= 128 {
                            Some("Cannot delete protected text.")
                        } else {
                            Some("Edit would join separate characters.")
                        }
                    }
                    key::ENTER => Some("Edit would join separate characters."),
                    key::ESCAPE | 0 | 255 => message,
                    _ => None,
                }
            }
        }
    }
}
